//! Telegram Bot API channel powered by `teloxide`.
//!
//! Implements [`get_hired_core::traits::Channel`] with:
//! - Outbound HTML messages & inline keyboard buttons
//! - Long-polling inbound command & callback-query stream (`/start`, `/help`, `/status`, `/pause`, `/resume`, `/digest`)
//! - Strict chat-ID authorization check for control commands

use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use teloxide::prelude::*;
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup, ParseMode};
use tokio::sync::{broadcast, RwLock};
use tokio_stream::Stream;
use tracing::{info, warn};

use get_hired_core::traits::{Channel, Inbound, InboundKind, Outbound};

/// Telegram channel backed by `teloxide`.
#[derive(Clone)]
pub struct TelegramChannel {
    bot: Bot,
    chat_id: Arc<RwLock<Option<i64>>>,
    tx: broadcast::Sender<Inbound>,
}

impl TelegramChannel {
    /// Construct a new Telegram channel using a bot token and optional authorized chat ID.
    pub fn new(bot_token: impl Into<String>, chat_id: Option<i64>) -> Self {
        let (tx, _) = broadcast::channel(128);
        Self {
            bot: Bot::new(bot_token.into()),
            chat_id: Arc::new(RwLock::new(chat_id)),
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
        Ok(me
            .username
            .clone()
            .unwrap_or_else(|| me.first_name.clone()))
    }

    /// Start background long-polling for Telegram messages and callback button clicks.
    ///
    /// Returns a handle that cancels polling when dropped or when shutdown is signaled.
    pub fn spawn_polling(&self) -> tokio::task::JoinHandle<()> {
        let bot = self.bot.clone();
        let authorized_chat = self.chat_id.clone();
        let tx = self.tx.clone();

        tokio::spawn(async move {
            let msg_auth = authorized_chat.clone();
            let msg_tx = tx.clone();
            let handler = dptree::entry()
                .branch(Update::filter_message().endpoint(
                    move |bot: Bot, msg: Message| {
                        let authorized_chat = msg_auth.clone();
                        let tx = msg_tx.clone();
                        async move {
                            handle_message(bot, msg, authorized_chat, tx).await
                        }
                    },
                ))
                .branch(Update::filter_callback_query().endpoint(
                    move |bot: Bot, q: CallbackQuery| {
                        let authorized_chat = authorized_chat.clone();
                        let tx = tx.clone();
                        async move {
                            handle_callback(bot, q, authorized_chat, tx).await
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
             • /status — Show pipeline & DB summary\n\
             • /digest — Run & send digest now\n\
             • /pause — Pause pipeline kill switch\n\
             • /resume — Resume pipeline\n\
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

    let inbound = parse_inbound_text(text, incoming_chat_id);
    let _ = tx.send(inbound);
    Ok(())
}

async fn handle_callback(
    bot: Bot,
    q: CallbackQuery,
    authorized_chat: Arc<RwLock<Option<i64>>>,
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
        let inbound = parse_callback_data(&data, incoming_chat_id);
        let _ = tx.send(inbound);
    }

    Ok(())
}

fn parse_inbound_text(text: &str, chat_id: i64) -> Inbound {
    let cmd = text.split_whitespace().next().unwrap_or("");
    let kind = match cmd {
        "/pause" => InboundKind::Pause,
        "/resume" => InboundKind::Resume,
        "/status" => InboundKind::Command("status".to_string()),
        "/digest" => InboundKind::Command("digest".to_string()),
        "/run" => InboundKind::Command("run".to_string()),
        other if other.starts_with('/') => {
            InboundKind::Command(other.trim_start_matches('/').to_string())
        }
        _ => InboundKind::Text,
    };

    Inbound {
        kind,
        data: Some(text.to_string()),
        from: format!("telegram:{}", chat_id),
    }
}

fn parse_callback_data(data: &str, chat_id: i64) -> Inbound {
    let kind = match data {
        "cmd:pause" => InboundKind::Pause,
        "cmd:resume" => InboundKind::Resume,
        "cmd:status" => InboundKind::Command("status".to_string()),
        "cmd:digest" => InboundKind::Command("digest".to_string()),
        s if s.starts_with("approve:") => InboundKind::Approve,
        s if s.starts_with("edit:") => InboundKind::Edit,
        s if s.starts_with("skip:") => InboundKind::Skip,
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

        let mut req = self
            .bot
            .send_message(ChatId(chat_id), message.text)
            .parse_mode(ParseMode::Html);

        if !message.buttons.is_empty() {
            let row: Vec<InlineKeyboardButton> = message
                .buttons
                .into_iter()
                .map(|b| InlineKeyboardButton::callback(b.label, b.callback_data))
                .collect();
            req = req.reply_markup(InlineKeyboardMarkup::new(vec![row]));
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
        assert_eq!(p.from, "telegram:42");

        let d = parse_inbound_text("/digest", 42);
        assert!(matches!(d.kind, InboundKind::Command(ref c) if c == "digest"));

        let cb = parse_callback_data("approve:draft-1", 42);
        assert!(matches!(cb.kind, InboundKind::Approve));
    }
}
