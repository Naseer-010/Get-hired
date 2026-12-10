//! Telegram Bot API channel powered by `teloxide`.
//!
//! Implements [`get_hired_core::traits::Channel`] with:
//! - Outbound HTML messages, inline keyboard buttons, and screenshot PNG attachments (`send_photo`)
//! - Long-polling inbound command & callback-query stream
//! - Interactive `Edit` reply state and one-time Answer Bank question prompt state
//! - Strict chat-ID authorization check for control commands

use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use teloxide::prelude::*;
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup, InputFile, ParseMode};
use tokio::sync::{broadcast, RwLock};
use tokio_stream::Stream;
use tracing::{info, warn};

use get_hired_core::traits::{Channel, Inbound, InboundKind, Outbound};

#[derive(Debug, Clone)]
struct PendingQuestion {
    app_id: String,
    question_pattern: String,
    is_sensitive: bool,
}

/// Telegram channel backed by `teloxide`.
#[derive(Clone)]
pub struct TelegramChannel {
    bot: Bot,
    chat_id: Arc<RwLock<Option<i64>>>,
    pending_edit_draft: Arc<RwLock<Option<String>>>,
    pending_question: Arc<RwLock<Option<PendingQuestion>>>,
    tx: broadcast::Sender<Inbound>,
}

impl TelegramChannel {
    /// Construct a new Telegram channel using a bot token and optional authorized chat ID.
    pub fn new(bot_token: impl Into<String>, chat_id: Option<i64>) -> Self {
        let (tx, _) = broadcast::channel(128);
        Self {
            bot: Bot::new(bot_token.into()),
            chat_id: Arc::new(RwLock::new(chat_id)),
            pending_edit_draft: Arc::new(RwLock::new(None)),
            pending_question: Arc::new(RwLock::new(None)),
            tx,
        }
    }

    /// Update the authorized chat ID at runtime (e.g. after `/start`).
    pub async fn set_chat_id(&self, chat_id: i64) {
        *self.chat_id.write().await = Some(chat_id);
    }

    /// Read the currently configured chat ID.
    pub async fn chat_id(&self) -> Option<i64> {
        *self.chat_id.read().await
    }

    /// Verify connectivity via Telegram `getMe` and return the bot's `@username`.
    pub async fn verify_connection(&self) -> anyhow::Result<String> {
        let me = self.bot.get_me().await?;
        Ok(me.username.clone().unwrap_or_else(|| me.first_name.clone()))
    }

    /// Start background long-polling for Telegram messages and callback button clicks.
    pub fn spawn_polling(&self) -> tokio::task::JoinHandle<()> {
        let bot = self.bot.clone();
        let authorized_chat = self.chat_id.clone();
        let pending_edit = self.pending_edit_draft.clone();
        let pending_q = self.pending_question.clone();
        let tx = self.tx.clone();

        tokio::spawn(async move {
            let msg_auth = authorized_chat.clone();
            let msg_edit = pending_edit.clone();
            let msg_q = pending_q.clone();
            let msg_tx = tx.clone();

            let handler =
                dptree::entry()
                    .branch(
                        Update::filter_message().endpoint(move |bot: Bot, msg: Message| {
                            let authorized_chat = msg_auth.clone();
                            let pending_edit = msg_edit.clone();
                            let pending_q = msg_q.clone();
                            let tx = msg_tx.clone();
                            async move {
                                handle_message(
                                    bot,
                                    msg,
                                    authorized_chat,
                                    pending_edit,
                                    pending_q,
                                    tx,
                                )
                                .await
                            }
                        }),
                    )
                    .branch(Update::filter_callback_query().endpoint(
                        move |bot: Bot, q: CallbackQuery| {
                            let authorized_chat = authorized_chat.clone();
                            let pending_edit = pending_edit.clone();
                            let tx = tx.clone();
                            async move {
                                handle_callback(bot, q, authorized_chat, pending_edit, tx).await
                            }
                        },
                    ));

            info!("Starting Telegram long-polling dispatcher");
            Dispatcher::builder(bot, handler).build().dispatch().await;
        })
    }
}

async fn is_authorized(authorized_chat: &Arc<RwLock<Option<i64>>>, incoming_id: i64) -> bool {
    let guard = authorized_chat.read().await;
    match *guard {
        Some(expected) => expected == incoming_id,
        None => false,
    }
}

async fn handle_message(
    bot: Bot,
    msg: Message,
    authorized_chat: Arc<RwLock<Option<i64>>>,
    pending_edit: Arc<RwLock<Option<String>>>,
    pending_q: Arc<RwLock<Option<PendingQuestion>>>,
    tx: broadcast::Sender<Inbound>,
) -> ResponseResult<()> {
    let incoming_chat_id = msg.chat.id.0;
    let Some(text) = msg.text().map(str::trim) else {
        return Ok(());
    };

    if text.starts_with("/start") || text.starts_with("/help") {
        let is_auth = is_authorized(&authorized_chat, incoming_chat_id).await;
        let reply = format!(
            "<b>get-hired bot online</b>\n\
             Your chat ID: <code>{}</code> (authorized: {})\n\n\
             Commands:\n\
             • /status — Show pipeline, outreach &amp; application summary\n\
             • /digest — Run &amp; send digest now\n\
             • /run — Run full pipeline once\n\
             • /pause — Pause pipeline kill switch\n\
             • /resume — Resume pipeline\n\
             • /cancel — Cancel pending edit or question\n\
             • /help — Show this message",
            incoming_chat_id, is_auth
        );
        bot.send_message(msg.chat.id, reply)
            .parse_mode(ParseMode::Html)
            .await?;
        return Ok(());
    }

    if !is_authorized(&authorized_chat, incoming_chat_id).await {
        warn!(
            incoming_chat_id,
            "Ignored Telegram message from unauthorized chat ID"
        );
        bot.send_message(
            msg.chat.id,
            format!(
                "Unauthorized chat ID ({}). Configure it via `get-hired telegram setup <TOKEN> --chat-id {}`.",
                incoming_chat_id, incoming_chat_id
            ),
        )
        .await?;
        return Ok(());
    }

    if text.starts_with("/cancel") {
        *pending_edit.write().await = None;
        *pending_q.write().await = None;
        bot.send_message(msg.chat.id, "Cancelled pending action.")
            .await?;
        return Ok(());
    }

    // Plain-text reply to active Draft Edit OR active Answer Bank prompt
    if !text.starts_with('/') {
        if let Some(draft_id) = pending_edit.write().await.take() {
            let _ = tx.send(Inbound {
                kind: InboundKind::Edit,
                data: Some(format!("{}\n{}", draft_id, text)),
                from: format!("telegram:{}", incoming_chat_id),
            });
            return Ok(());
        }
        if let Some(pq) = pending_q.write().await.take() {
            let payload = serde_json::json!({
                "app_id": pq.app_id,
                "question_pattern": pq.question_pattern,
                "answer": text,
                "is_sensitive": pq.is_sensitive,
            });
            let _ = tx.send(Inbound {
                kind: InboundKind::Command("answer".to_string()),
                data: Some(payload.to_string()),
                from: format!("telegram:{}", incoming_chat_id),
            });
            return Ok(());
        }
    }

    let inbound = parse_inbound_text(text, incoming_chat_id);
    let _ = tx.send(inbound);
    Ok(())
}

async fn handle_callback(
    bot: Bot,
    q: CallbackQuery,
    authorized_chat: Arc<RwLock<Option<i64>>>,
    pending_edit: Arc<RwLock<Option<String>>>,
    tx: broadcast::Sender<Inbound>,
) -> ResponseResult<()> {
    let _ = bot.answer_callback_query(q.id.clone()).await;

    let incoming_chat_id = q
        .message
        .as_ref()
        .map(|m| m.chat().id.0)
        .unwrap_or_default();

    if !is_authorized(&authorized_chat, incoming_chat_id).await {
        warn!(
            incoming_chat_id,
            "Ignored Telegram callback from unauthorized chat ID"
        );
        return Ok(());
    }

    if let Some(data) = q.data {
        if let Some(draft_id) = data.strip_prefix("edit:") {
            *pending_edit.write().await = Some(draft_id.to_string());
            if let Some(msg) = &q.message {
                let short = &draft_id[..8.min(draft_id.len())];
                let _ = bot
                    .send_message(
                        msg.chat().id,
                        format!(
                            "Reply with your revised message body for draft <code>{}</code> (or send /cancel):",
                            short
                        ),
                    )
                    .parse_mode(ParseMode::Html)
                    .await;
            }
            return Ok(());
        }

        let inbound = parse_callback_data(&data, incoming_chat_id);
        let _ = tx.send(inbound);
    }

    Ok(())
}

fn parse_inbound_text(text: &str, chat_id: i64) -> Inbound {
    let mut parts = text.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("");
    let rest = parts.next().map(str::trim).unwrap_or("");

    let (kind, data) = match cmd {
        "/pause" => (InboundKind::Pause, Some(text.to_string())),
        "/resume" => (InboundKind::Resume, Some(text.to_string())),
        "/approve" if !rest.is_empty() => (InboundKind::Approve, Some(format!("approve:{}", rest))),
        "/skip" if !rest.is_empty() => (InboundKind::Skip, Some(format!("skip:{}", rest))),
        "/edit" if !rest.is_empty() => {
            if let Some((id, body)) = rest.split_once(char::is_whitespace) {
                (
                    InboundKind::Edit,
                    Some(format!("{}\n{}", id.trim(), body.trim())),
                )
            } else {
                (InboundKind::Text, Some(text.to_string()))
            }
        }
        "/status" => (
            InboundKind::Command("status".to_string()),
            Some(text.to_string()),
        ),
        "/digest" => (
            InboundKind::Command("digest".to_string()),
            Some(text.to_string()),
        ),
        "/run" => (
            InboundKind::Command("run".to_string()),
            Some(text.to_string()),
        ),
        other if other.starts_with('/') => (
            InboundKind::Command(other.trim_start_matches('/').to_string()),
            Some(text.to_string()),
        ),
        _ => (InboundKind::Text, Some(text.to_string())),
    };

    Inbound {
        kind,
        data,
        from: format!("telegram:{}", chat_id),
    }
}

fn parse_callback_data(data: &str, chat_id: i64) -> Inbound {
    let kind = match data {
        "cmd:pause" => InboundKind::Pause,
        "cmd:resume" => InboundKind::Resume,
        "cmd:status" => InboundKind::Command("status".to_string()),
        "cmd:digest" => InboundKind::Command("digest".to_string()),
        s if s.starts_with("approve:") || s.starts_with("approve_app:") => InboundKind::Approve,
        s if s.starts_with("edit:") => InboundKind::Edit,
        s if s.starts_with("skip:") || s.starts_with("skip_app:") => InboundKind::Skip,
        s if s.starts_with("complete_app:") => InboundKind::Command(s.to_string()),
        other => InboundKind::Command(other.to_string()),
    };

    Inbound {
        kind,
        data: Some(data.to_string()),
        from: format!("telegram:{}", chat_id),
    }
}

#[async_trait]
impl Channel for TelegramChannel {
    async fn send(&self, message: Outbound) -> anyhow::Result<()> {
        let chat_id = self.chat_id().await.ok_or_else(|| {
            anyhow::anyhow!(
                "Telegram chat_id is not configured. Message your bot /start, then run `get-hired telegram setup <TOKEN> --chat-id <ID>`"
            )
        })?;

        // Track pending Answer Bank prompt if metadata indicates one
        if let Some(ref meta) = message.metadata {
            if let (Some(app_id), Some(q)) = (
                meta.get("pending_question_app_id").and_then(|v| v.as_str()),
                meta.get("question_pattern").and_then(|v| v.as_str()),
            ) {
                let is_sensitive = meta
                    .get("is_sensitive")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                *self.pending_question.write().await = Some(PendingQuestion {
                    app_id: app_id.to_string(),
                    question_pattern: q.to_string(),
                    is_sensitive,
                });
            }
        }

        let markup = if message.buttons.is_empty() {
            None
        } else {
            let row: Vec<InlineKeyboardButton> = message
                .buttons
                .into_iter()
                .map(|b| InlineKeyboardButton::callback(b.label, b.callback_data))
                .collect();
            Some(InlineKeyboardMarkup::new(vec![row]))
        };

        let screenshot_path = message
            .metadata
            .as_ref()
            .and_then(|m| m.get("screenshot_path"))
            .and_then(|v| v.as_str())
            .filter(|p| !p.trim().is_empty() && Path::new(p).exists())
            .map(str::to_string);

        if let Some(path) = screenshot_path {
            if message.text.chars().count() <= 950 {
                let mut req = self
                    .bot
                    .send_photo(ChatId(chat_id), InputFile::file(path))
                    .caption(message.text)
                    .parse_mode(ParseMode::Html);
                if let Some(kb) = markup {
                    req = req.reply_markup(kb);
                }
                req.await?;
                return Ok(());
            } else {
                self.bot
                    .send_photo(ChatId(chat_id), InputFile::file(path))
                    .await?;
            }
        }

        let mut req = self
            .bot
            .send_message(ChatId(chat_id), message.text)
            .parse_mode(ParseMode::Html);
        if let Some(kb) = markup {
            req = req.reply_markup(kb);
        }
        req.await?;
        Ok(())
    }

    fn events(&self) -> Pin<Box<dyn Stream<Item = Inbound> + Send>> {
        let rx = self.tx.subscribe();
        Box::pin(futures::stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(item) => return Some((item, rx)),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_command_and_callback_parsing() {
        let p = parse_inbound_text("/pause", 42);
        assert!(matches!(p.kind, InboundKind::Pause));

        let cb_app = parse_callback_data("approve_app:app-42", 42);
        assert!(matches!(cb_app.kind, InboundKind::Approve));

        let skip_app = parse_callback_data("skip_app:app-42", 42);
        assert!(matches!(skip_app.kind, InboundKind::Skip));

        let comp = parse_callback_data("complete_app:app-42", 42);
        assert!(matches!(comp.kind, InboundKind::Command(ref s) if s == "complete_app:app-42"));
    }
}
