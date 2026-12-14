//! Gmail API v1 client with OAuth2 installed-app flow, MIME Base64URL encoding,
//! type-safe `Approved<EmailPayload>` sending, and thread reply detection.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::RwLock;
use tracing::{debug, info, instrument};
use url::Url;

use get_hired_core::approval::Approved;

const GMAIL_API_BASE: &str = "https://gmail.googleapis.com/gmail/v1";
const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GMAIL_SCOPE: &str =
    "https://www.googleapis.com/auth/gmail.send https://www.googleapis.com/auth/gmail.readonly";

/// OAuth2 credentials and sender identity for Gmail API access.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GmailOAuthConfig {
    pub enabled: bool,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub refresh_token: Option<String>,
    pub sender_email: Option<String>,
    pub redirect_port: u16,
}

/// Payload required to send an email via [`EmailSender::send_email`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailPayload {
    pub to: String,
    pub from: String,
    pub subject: String,
    pub body: String,
    pub thread_id: Option<String>,
}

/// Receipt returned after sending (or dry-run simulating) an email.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendReceipt {
    pub gmail_message_id: String,
    pub gmail_thread_id: String,
    pub dry_run: bool,
}

/// Reply check result for a tracked Gmail thread.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadReplyStatus {
    pub replied: bool,
    pub snippet: Option<String>,
}

/// Abstraction over email delivery and reply checking (real Gmail or mock for tests).
#[async_trait]
pub trait EmailSender: Send + Sync {
    /// True only for an in-memory action adapter. Real transports must retain the default.
    fn is_mock(&self) -> bool {
        false
    }

    /// Whether the adapter is available to deliver a real message.
    fn can_deliver(&self) -> bool {
        true
    }

    /// Send an email. Requires an [`Approved<EmailPayload>`] token minted by `ApprovalGate`.
    async fn send_email(&self, approved: Approved<EmailPayload>) -> anyhow::Result<SendReceipt>;

    /// Check whether a recipient has replied in `thread_id`.
    async fn check_thread_replies(&self, thread_id: &str) -> anyhow::Result<ThreadReplyStatus>;
}

struct CachedAccessToken {
    token: String,
    expires_at: Instant,
}

/// Real Gmail REST API v1 client using OAuth2 refresh tokens.
pub struct GmailClient {
    http: Client,
    config: GmailOAuthConfig,
    token_cache: Arc<RwLock<Option<CachedAccessToken>>>,
    api_base: String,
}

impl GmailClient {
    pub fn new(config: GmailOAuthConfig) -> anyhow::Result<Self> {
        let http = Client::builder().timeout(Duration::from_secs(30)).build()?;
        Ok(Self {
            http,
            config,
            token_cache: Arc::new(RwLock::new(None)),
            api_base: GMAIL_API_BASE.to_string(),
        })
    }

    /// Build Google's OAuth2 authorization URL for `http://127.0.0.1:<port>/callback`.
    fn authorization_url(
        &self,
        redirect_uri: &str,
        state: &str,
        verifier: &str,
    ) -> anyhow::Result<String> {
        let client_id = self
            .config
            .client_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing gmail.client_id"))?;

        let mut url = Url::parse(GOOGLE_AUTH_URL)?;
        url.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", GMAIL_SCOPE)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("state", state)
            .append_pair("code_challenge_method", "S256")
            .append_pair(
                "code_challenge",
                &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)),
            );
        if let Some(email) = &self.config.sender_email {
            url.query_pairs_mut().append_pair("login_hint", email);
        }

        Ok(url.to_string())
    }

    /// Exchange an OAuth2 authorization `code` for an access + refresh token pair.
    async fn exchange_code(
        &self,
        code: &str,
        redirect_uri: &str,
        verifier: &str,
    ) -> anyhow::Result<OAuthTokenResponse> {
        let client_id = self
            .config
            .client_id
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("Missing gmail.client_id"))?;
        let client_secret = self
            .config
            .client_secret
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("Missing gmail.client_secret"))?;

        let resp = self
            .http
            .post(GOOGLE_TOKEN_URL)
            .form(&[
                ("code", code),
                ("client_id", client_id),
                ("client_secret", client_secret),
                ("redirect_uri", redirect_uri),
                ("grant_type", "authorization_code"),
                ("code_verifier", verifier),
            ])
            .send()
            .await?;

        if !resp.status().is_success() {
            anyhow::bail!("Google OAuth2 code exchange failed ({})", resp.status());
        }

        let token: OAuthTokenResponse = resp.json().await?;
        Ok(token)
    }

    /// Run a local loopback HTTP listener to complete the OAuth2 consent flow.
    ///
    /// Prints the consent URL, waits for Google's redirect to `127.0.0.1:<port>/callback`,
    /// exchanges the code, and returns the `refresh_token`.
    pub async fn run_local_oauth_flow(&self) -> anyhow::Result<String> {
        let listener = TcpListener::bind(("127.0.0.1", self.config.redirect_port)).await?;
        let redirect_uri = format!(
            "http://127.0.0.1:{}/callback",
            listener.local_addr()?.port()
        );
        let state = uuid::Uuid::new_v4().simple().to_string();
        let verifier = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let auth_url = self.authorization_url(&redirect_uri, &state, &verifier)?;

        println!("\nOpen this URL in your browser to authorize Gmail:\n\n  {auth_url}\n");
        println!("Waiting for Google consent for up to three minutes. Ctrl+C cancels.");
        let code = tokio::time::timeout(
            Duration::from_secs(180),
            wait_for_callback(listener, &state),
        )
        .await
        .map_err(|_| anyhow::anyhow!("Gmail consent timed out. Run /connect gmail to retry."))??;
        let token = self.exchange_code(&code, &redirect_uri, &verifier).await?;
        let refresh_token = token.refresh_token.ok_or_else(|| {
            anyhow::anyhow!("Google did not return a refresh token. Grant consent and retry.")
        })?;

        // Verify the linked account before enabling Gmail or persisting the refresh token.
        let mut config = self.config.clone();
        config.refresh_token = Some(refresh_token.clone());
        let email = GmailClient::new(config)?.verify_profile().await?;
        if let Some(expected) = &self.config.sender_email {
            anyhow::ensure!(
                expected.eq_ignore_ascii_case(&email),
                "Google authorized {email}. Sign in as {expected} and retry."
            );
        }
        Ok(refresh_token)
    }

    /// Obtain a valid bearer access token, refreshing from `refresh_token` when expired.
    pub async fn access_token(&self) -> anyhow::Result<String> {
        {
            let guard = self.token_cache.read().await;
            if let Some(ref cached) = *guard {
                if Instant::now() < cached.expires_at {
                    return Ok(cached.token.clone());
                }
            }
        }

        let client_id = self
            .config
            .client_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing gmail.client_id"))?;
        let client_secret = self
            .config
            .client_secret
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing gmail.client_secret"))?;
        let refresh_token = self
            .config
            .refresh_token
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!("Missing gmail.refresh_token — run `get-hired gmail auth`")
            })?;

        let resp = self
            .http
            .post(GOOGLE_TOKEN_URL)
            .form(&[
                ("client_id", client_id),
                ("client_secret", client_secret),
                ("refresh_token", refresh_token),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await?;

        if !resp.status().is_success() {
            anyhow::bail!("Google OAuth2 token refresh failed ({})", resp.status());
        }

        let token_resp: OAuthTokenResponse = resp.json().await?;
        let ttl = token_resp.expires_in.unwrap_or(3600).saturating_sub(60);
        let access = token_resp.access_token.clone();

        *self.token_cache.write().await = Some(CachedAccessToken {
            token: token_resp.access_token,
            expires_at: Instant::now() + Duration::from_secs(ttl),
        });

        Ok(access)
    }

    /// Verify Gmail API access via `users/me/profile` and return the mailbox email address.
    pub async fn verify_profile(&self) -> anyhow::Result<String> {
        let token = self.access_token().await?;
        let url = format!("{}/users/me/profile", self.api_base);
        let resp = self.http.get(&url).bearer_auth(&token).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("Gmail profile check failed ({})", resp.status());
        }
        let profile: GmailProfileResponse = resp.json().await?;
        Ok(profile.email_address)
    }
}

/// Encode an [`EmailPayload`] into RFC 5322 MIME + Base64URL (`URL_SAFE_NO_PAD`) for Gmail `raw`.
pub fn encode_mime_base64url(payload: &EmailPayload) -> String {
    let mime = format!(
        "From: {}\r\nTo: {}\r\nSubject: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=\"UTF-8\"\r\n\r\n{}",
        payload.from.replace(['\r', '\n'], ""),
        payload.to.replace(['\r', '\n'], ""),
        payload.subject.replace(['\r', '\n'], ""),
        payload.body
    );
    URL_SAFE_NO_PAD.encode(mime.as_bytes())
}

#[async_trait]
impl EmailSender for GmailClient {
    fn can_deliver(&self) -> bool {
        [
            &self.config.client_id,
            &self.config.client_secret,
            &self.config.refresh_token,
        ]
        .iter()
        .all(|value| value.as_deref().is_some_and(|text| !text.trim().is_empty()))
    }

    #[instrument(skip(self, approved))]
    async fn send_email(&self, approved: Approved<EmailPayload>) -> anyhow::Result<SendReceipt> {
        let dry_run = approved.is_dry_run();
        let payload = approved.into_inner();

        if dry_run {
            info!(to = %payload.to, subject = %payload.subject, "[DRY-RUN] Simulated Gmail send");
            return Ok(SendReceipt {
                gmail_message_id: format!("dry-msg-{}", chrono::Utc::now().timestamp_millis()),
                gmail_thread_id: payload.thread_id.unwrap_or_else(|| {
                    format!("dry-thread-{}", chrono::Utc::now().timestamp_millis())
                }),
                dry_run: true,
            });
        }

        let token = self.access_token().await?;
        let raw = encode_mime_base64url(&payload);
        let url = format!("{}/users/me/messages/send", self.api_base);

        let body = match payload.thread_id {
            Some(tid) => serde_json::json!({ "raw": raw, "threadId": tid }),
            None => serde_json::json!({ "raw": raw }),
        };

        let resp = self
            .http
            .post(&url)
            .bearer_auth(&token)
            .json(&body)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            anyhow::bail!("Gmail users.messages.send failed ({}): {}", status, text);
        }

        let sent: GmailSendResponse = resp.json().await?;
        debug!(id = %sent.id, thread_id = %sent.thread_id, "Sent email via Gmail API");

        Ok(SendReceipt {
            gmail_message_id: sent.id,
            gmail_thread_id: sent.thread_id,
            dry_run: false,
        })
    }

    #[instrument(skip(self))]
    async fn check_thread_replies(&self, thread_id: &str) -> anyhow::Result<ThreadReplyStatus> {
        if thread_id.starts_with("dry-thread-") {
            return Ok(ThreadReplyStatus {
                replied: false,
                snippet: None,
            });
        }

        let token = self.access_token().await?;
        let url = format!("{}/users/me/threads/{}", self.api_base, thread_id);
        let resp = self.http.get(&url).bearer_auth(&token).send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Gmail users.threads.get failed ({}): {}", status, body);
        }

        let thread: GmailThreadResponse = resp.json().await?;
        let sender_email = self.config.sender_email.as_deref().unwrap_or("");
        Ok(detect_inbound_reply(&thread, sender_email))
    }
}

/// Determine if a Gmail thread contains any message sent by someone other than our sender.
pub fn detect_inbound_reply(thread: &GmailThreadResponse, sender_email: &str) -> ThreadReplyStatus {
    let sender_lower = sender_email.trim().to_lowercase();
    for msg in &thread.messages {
        let is_sent_label = msg.label_ids.iter().any(|l| l == "SENT");
        let from_header = msg
            .payload
            .as_ref()
            .and_then(|p| {
                p.headers
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case("From"))
            })
            .map(|h| h.value.to_lowercase())
            .unwrap_or_default();

        let from_self = !sender_lower.is_empty() && from_header.contains(&sender_lower);
        if !is_sent_label && !from_self {
            return ThreadReplyStatus {
                replied: true,
                snippet: msg.snippet.clone(),
            };
        }
    }

    ThreadReplyStatus {
        replied: false,
        snippet: None,
    }
}

async fn wait_for_callback(listener: TcpListener, state: &str) -> anyhow::Result<String> {
    loop {
        let (mut socket, _) = listener.accept().await?;
        let mut line = String::new();
        let received = tokio::time::timeout(
            Duration::from_secs(3),
            BufReader::new(&mut socket).take(8192).read_line(&mut line),
        )
        .await;
        let callback = match received {
            Ok(Ok(_)) => parse_callback(&line, state),
            _ => None,
        };
        let (status, message) = match &callback {
            Some(Ok(_)) => (
                "200 OK",
                "Google returned consent. Return to Get Hired to check the connection.",
            ),
            Some(Err(_)) => (
                "200 OK",
                "Gmail consent was declined. You may close this tab.",
            ),
            None => (
                "400 Bad Request",
                "This request did not match the Gmail connection.",
            ),
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nConnection: close\r\n\r\n{message}"
        );
        let _ = tokio::time::timeout(
            Duration::from_secs(3),
            socket.write_all(response.as_bytes()),
        )
        .await;
        if let Some(callback) = callback {
            return callback;
        }
    }
}

fn parse_callback(line: &str, state: &str) -> Option<anyhow::Result<String>> {
    let mut fields = line.split_whitespace();
    if fields.next()? != "GET" {
        return None;
    }
    let target = fields.next()?.strip_prefix("/callback?")?;
    let pairs: HashMap<_, _> = url::form_urlencoded::parse(target.as_bytes()).collect();
    if pairs.get("state").map(|value| value.as_ref()) != Some(state) {
        return None;
    }
    if pairs.contains_key("error") {
        return Some(Err(anyhow::anyhow!("Google Gmail consent was declined")));
    }
    pairs
        .get("code")
        .filter(|code| !code.is_empty())
        .map(|code| Ok(code.to_string()))
}

#[derive(Debug, Deserialize)]
pub struct OAuthTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct GmailProfileResponse {
    #[serde(rename = "emailAddress")]
    email_address: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailSendResponse {
    id: String,
    thread_id: String,
}

#[derive(Debug, Deserialize)]
pub struct GmailThreadResponse {
    #[serde(default)]
    pub messages: Vec<GmailThreadMessage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GmailThreadMessage {
    #[serde(default)]
    pub label_ids: Vec<String>,
    #[serde(default)]
    pub snippet: Option<String>,
    #[serde(default)]
    pub payload: Option<GmailMessagePayload>,
}

#[derive(Debug, Deserialize)]
pub struct GmailMessagePayload {
    #[serde(default)]
    pub headers: Vec<GmailHeader>,
}

#[derive(Debug, Deserialize)]
pub struct GmailHeader {
    pub name: String,
    pub value: String,
}

/// Deterministic mock [`EmailSender`] for unit/integration tests and `--faux` runs.
#[derive(Default)]
pub struct MockEmailSender {
    sent: Arc<Mutex<Vec<EmailPayload>>>,
    replies: Arc<Mutex<HashMap<String, String>>>,
}

impl MockEmailSender {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return all email payloads passed to `send_email`.
    pub fn sent_emails(&self) -> Vec<EmailPayload> {
        self.sent.lock().unwrap().clone()
    }

    /// Simulate a reply arriving on `thread_id`.
    pub fn simulate_reply(&self, thread_id: impl Into<String>, snippet: impl Into<String>) {
        self.replies
            .lock()
            .unwrap()
            .insert(thread_id.into(), snippet.into());
    }
}

#[async_trait]
impl EmailSender for MockEmailSender {
    fn is_mock(&self) -> bool {
        true
    }

    async fn send_email(&self, approved: Approved<EmailPayload>) -> anyhow::Result<SendReceipt> {
        let dry_run = approved.is_dry_run();
        let payload = approved.into_inner();
        let idx = {
            let mut guard = self.sent.lock().unwrap();
            guard.push(payload.clone());
            guard.len()
        };
        let thread_id = payload
            .thread_id
            .unwrap_or_else(|| format!("mock-thread-{}", idx));
        Ok(SendReceipt {
            gmail_message_id: format!("mock-msg-{}", idx),
            gmail_thread_id: thread_id,
            dry_run,
        })
    }

    async fn check_thread_replies(&self, thread_id: &str) -> anyhow::Result<ThreadReplyStatus> {
        let snippet = self.replies.lock().unwrap().get(thread_id).cloned();
        Ok(ThreadReplyStatus {
            replied: snippet.is_some(),
            snippet,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loopback_ignores_unrelated_callbacks_and_accepts_matching_consent() {
        use tokio::net::TcpStream;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let callback = tokio::spawn(wait_for_callback(listener, "expected-state"));

        for (request, status) in [
            ("GET /favicon.ico HTTP/1.1", "400"),
            ("GET /callback?state=wrong&code=ignored HTTP/1.1", "400"),
            (
                "GET /callback?state=expected-state&code=test%2Bcode HTTP/1.1",
                "200",
            ),
        ] {
            let mut socket = TcpStream::connect(address).await.unwrap();
            socket
                .write_all(format!("{request}\r\n\r\n").as_bytes())
                .await
                .unwrap();
            let mut response = String::new();
            socket.read_to_string(&mut response).await.unwrap();
            assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
        }
        assert_eq!(callback.await.unwrap().unwrap(), "test+code");
    }

    #[test]
    fn authorization_url_binds_google_consent_to_session_and_permissions() {
        let client = GmailClient::new(GmailOAuthConfig {
            client_id: Some("test-desktop-client".into()),
            sender_email: Some("candidate@example.com".into()),
            ..Default::default()
        })
        .unwrap();
        let url = client
            .authorization_url("http://127.0.0.1:54321/callback", "state", "verifier")
            .unwrap();
        let url = Url::parse(&url).unwrap();
        let query: HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(query["state"], "state");
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(
            query["code_challenge"],
            URL_SAFE_NO_PAD.encode(Sha256::digest(b"verifier"))
        );
        assert_eq!(query["login_hint"], "candidate@example.com");
        assert_eq!(query["scope"], GMAIL_SCOPE);
        assert!(!client.can_deliver());
    }

    use get_hired_core::approval::{ApprovalDecision, ApprovalGate};

    #[test]
    fn test_mime_base64url_and_reply_detection() {
        let payload = EmailPayload {
            to: "founder@acme.io".to_string(),
            from: "me@example.com".to_string(),
            subject: "Quick question".to_string(),
            body: "Hello!".to_string(),
            thread_id: None,
        };
        let encoded = encode_mime_base64url(&payload);
        assert!(!encoded.contains('+'));
        assert!(!encoded.contains('/'));
        assert!(!encoded.contains('='));

        let decoded = String::from_utf8(URL_SAFE_NO_PAD.decode(encoded).unwrap()).unwrap();
        assert!(decoded.contains("To: founder@acme.io"));
        assert!(decoded.contains("Hello!"));

        let thread = GmailThreadResponse {
            messages: vec![
                GmailThreadMessage {
                    label_ids: vec!["SENT".to_string()],
                    snippet: Some("Initial".to_string()),
                    payload: Some(GmailMessagePayload {
                        headers: vec![GmailHeader {
                            name: "From".to_string(),
                            value: "me@example.com".to_string(),
                        }],
                    }),
                },
                GmailThreadMessage {
                    label_ids: vec!["INBOX".to_string()],
                    snippet: Some("Let's talk Tuesday!".to_string()),
                    payload: Some(GmailMessagePayload {
                        headers: vec![GmailHeader {
                            name: "From".to_string(),
                            value: "Founder <founder@acme.io>".to_string(),
                        }],
                    }),
                },
            ],
        };
        let reply = detect_inbound_reply(&thread, "me@example.com");
        assert!(reply.replied);
        assert_eq!(reply.snippet.as_deref(), Some("Let's talk Tuesday!"));
    }

    #[tokio::test]
    async fn test_mock_email_sender_requires_approved_token() {
        let sender = MockEmailSender::new();
        let gate = ApprovalGate::new(false);
        let approved = gate
            .mint(
                EmailPayload {
                    to: "cto@startup.io".to_string(),
                    from: "me@example.com".to_string(),
                    subject: "Hello".to_string(),
                    body: "Body".to_string(),
                    thread_id: None,
                },
                ApprovalDecision::Human {
                    approver: "tg:1".to_string(),
                    channel: "telegram".to_string(),
                },
            )
            .unwrap();

        let receipt = sender.send_email(approved).await.unwrap();
        assert!(!receipt.dry_run);
        assert_eq!(receipt.gmail_thread_id, "mock-thread-1");

        sender.simulate_reply("mock-thread-1", "Thanks for reaching out!");
        let status = sender.check_thread_replies("mock-thread-1").await.unwrap();
        assert!(status.replied);
    }
}
