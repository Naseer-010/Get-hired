//! Interactive, nonce-bound Telegram pairing. Tokens never appear in diagnostics.
//!
//! Protocol: https://core.telegram.org/bots/api#getupdates and
//! https://core.telegram.org/bots/features#deep-linking.
use crate::config::AppConfig;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const API: &str = "https://api.telegram.org";
const PAIRING_SECONDS: u64 = 120;

/// Connect Telegram using a hidden BotFather token and a one-use private-chat link.
/// A numeric chat ID explicitly selects an existing private chat or group instead.
pub async fn telegram(config: &mut AppConfig, path: &Path, chat_id: Option<i64>) -> Result<()> {
    println!("Create a bot with https://t.me/BotFather using /newbot, then copy its token.");
    println!("The token is hidden during entry. Press Enter to reuse an existing saved token.");
    let entered = crate::settings::prompt_secret("BotFather token")?;
    let token = if entered.trim().is_empty() {
        config
            .telegram
            .bot_token
            .clone()
            .context("No saved token; paste the token from BotFather")?
    } else {
        entered.trim().to_string()
    };
    validate_token(&token)?;

    // Release this service's long poll before pairing; a failed relink remains disabled.
    deactivate(config, path)?;
    println!("Telegram delivery is disabled while pairing. Failed pairing leaves it disabled.");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let api = TelegramApi::new(API, &token)?;
    let username = api.username().await?;
    let webhook = api.call("getWebhookInfo", json!({})).await?;
    anyhow::ensure!(webhook.get("url").and_then(Value::as_str).unwrap_or("").is_empty(),
        "This bot has an active webhook. Disable it in the other bot deployment before linking; get-hired uses long polling. No webhook was changed.");
    let selected = if let Some(id) = chat_id {
        anyhow::ensure!(id != 0, "Chat ID cannot be zero");
        println!("Verifying the explicitly selected Telegram chat {id} with @{username}.");
        id
    } else {
        let nonce = format!("gethired_{}", uuid::Uuid::new_v4().simple());
        let started = unix_seconds()?;
        println!("Open this one-time link and press Start in your PRIVATE chat:");
        println!("https://t.me/{username}?start={nonce}");
        println!("Waiting up to {PAIRING_SECONDS} seconds. Keep this link private.");
        tokio::time::timeout(Duration::from_secs(PAIRING_SECONDS), api.wait_for_pairing(&nonce, started)).await
            .map_err(|_| anyhow::anyhow!("Pairing timed out. Telegram remains disabled; run link telegram again for a fresh link."))??
    };
    confirm_and_save(&api, config, path, &token, selected).await?;
    println!("Telegram linked to chat {selected} using @{username}. The running agent will reload this connection.");
    Ok(())
}

fn deactivate(config: &mut AppConfig, path: &Path) -> Result<()> {
    let mut disabled = config.clone();
    disabled.telegram.enabled = false;
    crate::settings::persist(config, disabled, path, Some("telegram.enabled"))
}

/// Remove a saved integration. Invalid names never modify the configuration.
pub async fn unlink(config: &mut AppConfig, path: &Path, service: &str) -> Result<()> {
    let mut next = config.clone();
    match service.to_ascii_lowercase().as_str() {
        "telegram" => {
            next.telegram.enabled = false;
            next.telegram.bot_token = None;
            next.telegram.chat_id = None;
        }
        "gmail" => {
            next.gmail.enabled = false;
            next.gmail.client_id = None;
            next.gmail.client_secret = None;
            next.gmail.refresh_token = None;
            next.gmail.sender_email = None;
        }
        _ => anyhow::bail!("Unknown integration. Use telegram or gmail."),
    }
    crate::settings::persist(config, next, path, None)?;
    println!("{service} unlinked locally. The agent will reload its configuration. Revoke credentials with the provider separately if required.");
    Ok(())
}

/// Redacted connection status; never includes tokens, client secrets, or refresh tokens.
pub fn status(config: &AppConfig) -> String {
    let telegram = if config.telegram.enabled
        && config.telegram.bot_token.is_some()
        && config.telegram.chat_id.is_some()
    {
        "linked"
    } else if config.telegram.bot_token.is_some() {
        "disabled / incomplete"
    } else {
        "not linked"
    };
    let gmail = if config.gmail.enabled
        && config.gmail.refresh_token.is_some()
        && config.gmail.sender_email.is_some()
    {
        "linked"
    } else if config.gmail.client_id.is_some() {
        "disabled / incomplete"
    } else {
        "not linked"
    };
    format!("Telegram: {telegram}\nGmail: {gmail}")
}

fn validate_token(token: &str) -> Result<()> {
    let valid = token.len() <= 200
        && token.split_once(':').is_some_and(|(id, secret)| {
            !id.is_empty()
                && id.bytes().all(|c| c.is_ascii_digit())
                && !secret.is_empty()
                && secret
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        });
    anyhow::ensure!(
        valid,
        "Invalid BotFather token format. Paste the token only; it has not been displayed or saved."
    );
    Ok(())
}

fn unix_seconds() -> Result<i64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("System clock is before Unix epoch")?
        .as_secs() as i64)
}

struct TelegramApi {
    http: reqwest::Client,
    base: String,
    token: String,
}
impl TelegramApi {
    fn new(base: &str, token: &str) -> Result<Self> {
        validate_token(token)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| anyhow::anyhow!("Unable to initialize Telegram connection"))?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            token: token.into(),
        })
    }
    async fn call(&self, method: &str, payload: Value) -> Result<Value> {
        // Telegram puts the credential in the path. Never propagate reqwest errors,
        // raw responses, or API descriptions, all of which may include that path.
        let mut response = self.http.post(format!("{}/bot{}/{}", self.base, self.token, method)).json(&payload).send().await
            .map_err(|_| anyhow::anyhow!("Telegram connection failed or timed out. Check your network and retry; token hidden."))?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(api_error(status));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| anyhow::anyhow!("Telegram response could not be read; token hidden."))?
        {
            anyhow::ensure!(
                bytes.len() + chunk.len() <= 1024 * 1024,
                "Telegram response exceeded the pairing limit"
            );
            bytes.extend_from_slice(&chunk);
        }
        let response: Value = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("Telegram returned an invalid response; token hidden."))?;
        if response.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(api_error(
                response
                    .get("error_code")
                    .and_then(Value::as_u64)
                    .unwrap_or(500) as u16,
            ));
        }
        response
            .get("result")
            .cloned()
            .context("Telegram returned no result; token hidden.")
    }
    async fn username(&self) -> Result<String> {
        let me = self.call("getMe", json!({})).await?;
        let username = me
            .get("username")
            .and_then(Value::as_str)
            .context("Bot has no username; check BotFather")?;
        anyhow::ensure!(
            me.get("is_bot").and_then(Value::as_bool) == Some(true)
                && !username.is_empty()
                && username
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_'),
            "Telegram did not identify a valid bot"
        );
        Ok(username.to_string())
    }
    async fn wait_for_pairing(&self, nonce: &str, started: i64) -> Result<i64> {
        let mut offset = 0i64;
        loop {
            let updates = self
                .call(
                    "getUpdates",
                    json!({"offset":offset,"timeout":20,"limit":100,"allowed_updates":["message"]}),
                )
                .await?;
            let updates = updates
                .as_array()
                .context("Telegram returned an invalid updates list")?;
            let minimum = offset;
            for update in updates {
                let Some(id) = update.get("update_id").and_then(Value::as_i64) else {
                    continue;
                };
                if id < minimum {
                    continue;
                }
                offset = offset.max(id.saturating_add(1));
                if let Some(chat) = pairing_chat(update, nonce, started) {
                    return Ok(chat);
                }
            }
        }
    }
}
fn api_error(code: u16) -> anyhow::Error {
    match code {
        401 | 404 => anyhow::anyhow!("Telegram rejected the bot token. Obtain a valid token from BotFather."),
        403 => anyhow::anyhow!("Telegram denied this chat. Start the bot or add it to the selected group and allow messages."),
        409 => anyhow::anyhow!("Telegram polling conflict (409). Another process or webhook is consuming this bot. Stop that poller, wait for the agent to reload, and retry. For a known chat use link telegram --chat-id ID without polling."),
        429 => anyhow::anyhow!("Telegram rate limit reached. Wait before trying to link again."),
        _ => anyhow::anyhow!("Telegram request failed (HTTP/API {code}); token and server response hidden."),
    }
}
fn pairing_chat(update: &Value, nonce: &str, started: i64) -> Option<i64> {
    update.get("update_id")?.as_i64()?;
    let message = update.get("message")?;
    let id = message.get("chat")?.get("id")?.as_i64()?;
    if id <= 0
        || message["chat"]["type"] != "private"
        || message["from"]["id"].as_i64()? != id
        || message["from"]["is_bot"].as_bool()?
        || message["date"].as_i64()? < started
        || message["text"].as_str()? != format!("/start {nonce}")
    {
        return None;
    }
    Some(id)
}
async fn confirm_and_save(
    api: &TelegramApi,
    config: &mut AppConfig,
    path: &Path,
    token: &str,
    id: i64,
) -> Result<()> {
    let result = api.call("sendMessage", json!({"chat_id":id,"text":"get-hired verified this Telegram connection. Finalizing the local link. External applications and outreach still require your approval."})).await?;
    anyhow::ensure!(
        result["chat"]["id"].as_i64() == Some(id),
        "Telegram confirmation did not match the selected chat. Connection remains disabled."
    );
    let mut next = config.clone();
    next.telegram.bot_token = Some(token.into());
    next.telegram.chat_id = Some(id);
    next.telegram.enabled = true;
    crate::settings::persist(config, next, path, None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn mock(responses: Vec<(u16, Value)>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let mut requests = Vec::new();
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let count = stream.read(&mut buffer).await.unwrap();
                    if count == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..count]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&request[..end]).to_lowercase();
                        let len: usize = headers
                            .lines()
                            .find_map(|line| {
                                line.strip_prefix("content-length: ")
                                    .and_then(|s| s.parse().ok())
                            })
                            .unwrap_or(0);
                        if request.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                requests.push(String::from_utf8(request).unwrap());
                let body = body.to_string();
                stream.write_all(format!("HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
            requests
        });
        (format!("http://{address}"), task)
    }
    fn update(nonce: &str) -> Value {
        json!({"update_id":40,"message":{"date":100,"text":format!("/start {nonce}"),"chat":{"id":42,"type":"private"},"from":{"id":42,"is_bot":false}}})
    }
    #[test]
    fn exact_nonce_and_fresh_private_human_message_only() {
        let valid = update("one-time");
        assert_eq!(pairing_chat(&valid, "one-time", 100), Some(42));
        assert_eq!(pairing_chat(&valid, "other", 100), None);
        assert_eq!(pairing_chat(&valid, "one-time", 101), None);
        for (field, value) in [("type", json!("group")), ("id", json!(-42))] {
            let mut invalid = valid.clone();
            invalid["message"]["chat"][field] = value;
            assert_eq!(pairing_chat(&invalid, "one-time", 100), None);
        }
        let mut invalid = valid.clone();
        invalid["message"]["from"]["is_bot"] = json!(true);
        assert_eq!(pairing_chat(&invalid, "one-time", 100), None);
        let mut invalid = valid.clone();
        invalid["message"]["from"]["id"] = json!(99);
        assert_eq!(pairing_chat(&invalid, "one-time", 100), None);
        let mut invalid = valid;
        invalid["message"]["text"] = json!("/start one-time extra");
        assert_eq!(pairing_chat(&invalid, "one-time", 100), None);
    }
    #[tokio::test]
    async fn polling_ignores_unrelated_updates_and_advances_offset() {
        let (url, server) = mock(vec![
            (200, json!({"ok":true,"result":[update("old")]})),
            (
                200,
                json!({"ok":true,"result":[{
                    "update_id":41,"message":update("fresh")["message"]
                }]}),
            ),
        ])
        .await;
        let api = TelegramApi::new(&url, "123:dummy-secret").unwrap();
        assert_eq!(api.wait_for_pairing("fresh", 100).await.unwrap(), 42);
        let requests = server.await.unwrap();
        assert!(requests[1].contains("\"offset\":41"));
    }
    #[tokio::test]
    async fn errors_never_expose_token_or_remote_description() {
        for code in [401, 403, 409, 429, 500] {
            let (url, server) = mock(vec![(
                code,
                json!({"ok":false,"description":"123:do-not-print"}),
            )])
            .await;
            let api = TelegramApi::new(&url, "123:do-not-print").unwrap();
            let error = format!("{:#}", api.call("getMe", json!({})).await.unwrap_err());
            assert!(!error.contains("do-not-print"));
            if code == 409 {
                assert!(error.contains("polling conflict"));
            }
            server.await.unwrap();
        }
        let api = TelegramApi::new("http://127.0.0.1:1", "123:do-not-print").unwrap();
        assert!(!format!("{:#}", api.username().await.unwrap_err()).contains("do-not-print"));
    }
    #[tokio::test]
    async fn configuration_is_saved_only_after_matching_confirmation() {
        let folder = std::env::temp_dir().join(format!("get-hired-link-{}", uuid::Uuid::new_v4()));
        let path = folder.join("config.toml");
        let mut config = AppConfig::default();
        config.telegram.enabled = true;
        config.telegram.bot_token = Some("123:old-token".into());
        deactivate(&mut config, &path).unwrap();
        let before = std::fs::read_to_string(&path).unwrap()
            + "\n[custom_plugin]\nprovider_secret = \"keep-plugin-secret\"\n";
        std::fs::write(&path, &before).unwrap();
        let (url, server) = mock(vec![(200, json!({"ok":true,"result":{"chat":{"id":99}}}))]).await;
        let api = TelegramApi::new(&url, "123:new-token").unwrap();
        assert!(
            confirm_and_save(&api, &mut config, &path, "123:new-token", 42)
                .await
                .is_err()
        );
        assert!(!config.telegram.enabled);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        server.await.unwrap();
        let (url, server) = mock(vec![(200, json!({"ok":true,"result":{"chat":{"id":42}}}))]).await;
        let api = TelegramApi::new(&url, "123:new-token").unwrap();
        confirm_and_save(&api, &mut config, &path, "123:new-token", 42)
            .await
            .unwrap();
        assert!(config.telegram.enabled);
        assert_eq!(config.telegram.chat_id, Some(42));
        let persisted = std::fs::read_to_string(&path).unwrap();
        assert!(persisted.contains("123:new-token"));
        assert!(persisted.contains("keep-plugin-secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(!status(&config).contains("new-token"));
        unlink(&mut config, &path, "telegram").await.unwrap();
        assert!(
            !config.telegram.enabled
                && config.telegram.bot_token.is_none()
                && config.telegram.chat_id.is_none()
        );
        server.await.unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn token_validation_and_redacted_status() {
        for invalid in ["", "secret", "1:secret/evil", "1:secret\n", "abc:secret"] {
            assert!(validate_token(invalid).is_err());
        }
        let mut config = AppConfig::default();
        config.gmail.client_secret = Some("private-secret".into());
        assert!(!status(&config).contains("private-secret"));
    }
}
