//! Opt-in background observers. No sending, browser submission, or approval capabilities.
use crate::config::AppConfig;
use anyhow::{Context, Result};
use get_hired_core::{
    evidence::{Evidence, EvidenceCategory},
    profile::UserProfile,
};
use get_hired_llm::build_provider;
use get_hired_store::{
    repos::{AuditRepo, LearningRepo, ProfileRepo},
    Database,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitoringConfig {
    pub github_enabled: bool,
    /// If unset, use the ingested profile's GitHub username/URL.
    pub github_username: Option<String>,
    pub resume_paths: Vec<String>,
    pub interval_seconds: u64,
    /// Bounds work and API usage per poll. Pagination restarts each poll.
    pub github_max_pages: usize,
    pub learning_enabled: bool,
}
impl Default for MonitoringConfig {
    fn default() -> Self {
        Self {
            github_enabled: false,
            github_username: None,
            resume_paths: vec![],
            interval_seconds: 900,
            github_max_pages: 10,
            learning_enabled: true,
        }
    }
}

pub async fn poll(config: &AppConfig, db: &Database) -> Result<Vec<String>> {
    let mut notices = Vec::new();
    // Resume first; GitHub will use the resulting profile and evidence.
    for path in &config.monitoring.resume_paths {
        match refresh_resume(path, config, db).await {
            Ok(true) => notices.push(format!("Resume refreshed: {path}")),
            Ok(false) => {}
            Err(e) => notices.push(format!("Resume refresh failed ({path}): {e:#}")),
        }
    }
    if config.monitoring.github_enabled {
        match sync_github(config, db, "https://api.github.com").await {
            Ok(count) if count > 0 => notices.push(format!(
                "GitHub: {count} new or updated evidence observations"
            )),
            Ok(_) => {}
            Err(e) => notices.push(format!("GitHub sync failed: {e:#}")),
        }
    }
    for notice in &notices {
        AuditRepo::log(
            db.pool(),
            "profile_monitor",
            None,
            Some(&serde_json::json!({"message":notice})),
        )
        .await?;
    }
    Ok(notices)
}

async fn refresh_resume(path: &str, config: &AppConfig, db: &Database) -> Result<bool> {
    let canonical = tokio::fs::canonicalize(path).await?;
    let metadata = tokio::fs::metadata(&canonical).await?;
    anyhow::ensure!(
        metadata.len() <= 2 * 1024 * 1024,
        "Resume exceeds 2 MiB limit"
    );
    let content = tokio::fs::read_to_string(&canonical).await?;
    let current = ProfileRepo::load(db.pool())
        .await?
        .context("Ingest a profile before enabling resume monitoring")?;
    let key = format!("resume:{}:{}", current.id, canonical.display());
    if LearningRepo::state(db.pool(), &key).await?.as_deref() == Some(&content) {
        return Ok(false);
    }
    let mut next: UserProfile = match Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
    {
        "json" => serde_json::from_str(&content)?,
        "toml" => toml::from_str(&content)?,
        "md" | "txt" => {
            let llm = build_provider(&config.drafting_llm)?;
            crate::profile::parse_unstructured_profile(&content, llm.as_ref()).await?
        }
        _ => anyhow::bail!("Supported monitored resume formats: json, toml, md, txt"),
    };
    anyhow::ensure!(
        !next.name.trim().is_empty() && !next.email.trim().is_empty(),
        "Resume requires name and email"
    );
    // Parsing can take time; preserve settings changed while the model was running.
    let latest = ProfileRepo::load(db.pool())
        .await?
        .context("Profile removed during resume parsing")?;
    anyhow::ensure!(
        latest.id == current.id,
        "Profile changed during resume parsing; retry next poll"
    );
    let current = latest;
    // Monitoring updates evidence, never identity, explicit preferences, or authorization policy.
    next.id = current.id;
    next.preferences = current.preferences;
    next.rubric = current.rubric;
    next.safety_limits = current.safety_limits;
    next.created_at = current.created_at;
    if next.github.is_none() {
        next.github = current.github;
    }
    next.resume_path = current.resume_path;
    next.build_evidence_bank();
    LearningRepo::refresh_resume(db.pool(), &key, &content, &next).await?;
    Ok(true)
}

fn username(raw: &str) -> Result<String> {
    let raw = raw.trim().trim_end_matches('/');
    let name = raw
        .strip_prefix("https://github.com/")
        .or_else(|| raw.strip_prefix("http://github.com/"))
        .unwrap_or(raw);
    anyhow::ensure!(
        !name.is_empty()
            && name.len() <= 39
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "Invalid GitHub username"
    );
    Ok(name.to_string())
}

async fn sync_github(config: &AppConfig, db: &Database, api: &str) -> Result<usize> {
    let profile = ProfileRepo::load(db.pool())
        .await?
        .context("Ingest a profile before enabling GitHub monitoring")?;
    let user = username(
        config
            .monitoring
            .github_username
            .as_deref()
            .or(profile.github.as_deref())
            .context("Set monitoring.github_username or profile.github")?,
    )?;
    let client = reqwest::Client::builder()
        .user_agent("get-hired/0.1")
        .timeout(std::time::Duration::from_secs(30))
        .build()?;
    let token = std::env::var("GITHUB_TOKEN").ok();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let delay_key = format!("github:{}:{user}:next_poll", profile.id);
    if LearningRepo::state(db.pool(), &delay_key)
        .await?
        .and_then(|s| s.parse::<u64>().ok())
        .is_some_and(|due| due > now)
    {
        return Ok(0);
    }
    let mut next_poll = now + 60;
    let mut count = 0;
    for kind in ["repos", "events/public"] {
        for page in 1..=config
            .monitoring
            .github_max_pages
            .clamp(1, if kind == "repos" { 100 } else { 3 })
        {
            let url = format!(
                "{api}/users/{user}/{kind}?per_page=100&page={page}{}",
                if kind == "repos" {
                    "&sort=pushed&direction=desc"
                } else {
                    ""
                }
            );
            let cache_key = format!("github:{}:page:{url}", profile.id);
            let cached: Option<Value> = LearningRepo::state(db.pool(), &cache_key)
                .await?
                .and_then(|s| serde_json::from_str(&s).ok());
            let mut request = client
                .get(&url)
                .header("Accept", "application/vnd.github+json");
            if let Some(ref token) = token {
                request = request.bearer_auth(token);
            }
            if let Some(etag) = cached.as_ref().and_then(|v| v["etag"].as_str()) {
                request = request.header("If-None-Match", etag);
            }
            let response = request.send().await?;
            if let Some(seconds) = response
                .headers()
                .get("x-poll-interval")
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
            {
                next_poll = next_poll.max(now.saturating_add(seconds));
            }
            if matches!(response.status().as_u16(), 403 | 429) {
                let reset = response
                    .headers()
                    .get("x-ratelimit-reset")
                    .and_then(|h| h.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(now + 3600);
                let retry = response
                    .headers()
                    .get("retry-after")
                    .and_then(|h| h.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(60);
                LearningRepo::set_state(
                    db.pool(),
                    &delay_key,
                    &reset.max(now.saturating_add(retry)).to_string(),
                )
                .await?;
                anyhow::bail!(
                    "GitHub rate limited or denied the request ({}); backing off",
                    response.status()
                );
            }
            let not_modified = response.status() == reqwest::StatusCode::NOT_MODIFIED;
            anyhow::ensure!(not_modified || response.status().is_success(), "GitHub returned {} (rate limit, permissions, or account unavailable); retry next poll", response.status());
            let etag = response
                .headers()
                .get("etag")
                .and_then(|h| h.to_str().ok())
                .map(str::to_string);
            let items: Vec<Value> = if not_modified {
                serde_json::from_value(
                    cached.context("304 response without cached page")?["items"].clone(),
                )?
            } else {
                let items: Vec<Value> = response.json().await?;
                LearningRepo::set_state(
                    db.pool(),
                    &cache_key,
                    &serde_json::json!({"etag": etag, "items": items}).to_string(),
                )
                .await?;
                items
            };
            let length = items.len();
            for item in items {
                if kind == "events/public"
                    && item["actor"]["login"]
                        .as_str()
                        .is_none_or(|s| !s.eq_ignore_ascii_case(&user))
                {
                    continue;
                }
                let Some(id) = item["id"]
                    .as_u64()
                    .map(|n| n.to_string())
                    .or_else(|| item["id"].as_str().map(str::to_string))
                else {
                    continue;
                };
                let (claim, source) = if kind == "repos" {
                    // Ownership is not authorship: forks are described accurately, never as achievements.
                    let name = item["full_name"]
                        .as_str()
                        .context("Repository missing full_name")?;
                    let source = format!("github:{user}:repo:{id}");
                    (format!("GitHub account {user} has {} repository {name} (language: {}; last pushed: {}).", if item["fork"].as_bool() == Some(true) { "a fork of" } else { "the" }, item["language"].as_str().unwrap_or("unspecified"), item["pushed_at"].as_str().unwrap_or("unknown")), source)
                } else {
                    (
                        format!(
                            "GitHub account {user} recorded {} activity on {} at {}.",
                            item["type"].as_str().unwrap_or("public"),
                            item["repo"]["name"]
                                .as_str()
                                .unwrap_or("unknown repository"),
                            item["created_at"].as_str().unwrap_or("unknown time")
                        ),
                        format!("github:{user}:event:{id}"),
                    )
                };
                if kind == "events/public"
                    && !matches!(
                        item["type"].as_str(),
                        Some(
                            "PushEvent"
                                | "PullRequestEvent"
                                | "PullRequestReviewEvent"
                                | "IssuesEvent"
                                | "IssueCommentEvent"
                                | "CreateEvent"
                                | "ReleaseEvent"
                        )
                    )
                {
                    continue;
                }
                let value = if kind == "repos" {
                    serde_json::json!({"id": item["id"], "full_name":item["full_name"], "html_url":item["html_url"], "description":item["description"], "fork":item["fork"], "language":item["language"], "topics":item["topics"], "pushed_at":item["pushed_at"]}).to_string()
                } else {
                    item.to_string()
                };
                let key = format!("github:{}:{kind}:{id}", profile.id);
                let evidence = Evidence::new(EvidenceCategory::OpenSource, claim, source)
                    .with_details(value.clone());
                if LearningRepo::observe(db.pool(), &key, &value, &evidence).await? {
                    count += 1;
                }
            }
            if length < 100 {
                break;
            }
        }
    }
    LearningRepo::set_state(db.pool(), &delay_key, &next_poll.to_string()).await?;
    Ok(count)
}

pub fn spawn(config: AppConfig, db: Database) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(
            config.monitoring.interval_seconds.max(60),
        ));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            match poll(&config, &db).await {
                Ok(notices) => {
                    for notice in notices {
                        tracing::info!("{notice}");
                    }
                }
                Err(e) => tracing::warn!("Profile monitoring failed: {e:#}"),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use get_hired_store::repos::EvidenceRepo;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn resume_changes_are_atomic_and_preserve_policy_and_github() {
        let db = Database::in_memory().await.unwrap();
        let mut original = UserProfile::new("Ada", "ada@example.com");
        original
            .preferences
            .excluded_companies
            .push("Excluded".into());
        original.safety_limits.daily_email_cap = 1;
        ProfileRepo::save(db.pool(), &original).await.unwrap();
        let evidence = Evidence::new(
            EvidenceCategory::OpenSource,
            "Public activity",
            "github:ada:event:1",
        );
        LearningRepo::observe(db.pool(), "gh", "1", &evidence)
            .await
            .unwrap();
        let path = std::env::temp_dir().join(format!("resume-{}.json", uuid::Uuid::new_v4()));
        tokio::fs::write(
            &path,
            r#"{"name":"Ada","email":"ada@example.com","skills":["Rust"]}"#,
        )
        .await
        .unwrap();
        let config = AppConfig::default();
        assert!(refresh_resume(path.to_str().unwrap(), &config, &db)
            .await
            .unwrap());
        assert!(!refresh_resume(path.to_str().unwrap(), &config, &db)
            .await
            .unwrap());
        let p = ProfileRepo::load(db.pool()).await.unwrap().unwrap();
        assert_eq!(p.id, original.id);
        assert_eq!(p.safety_limits.daily_email_cap, 1);
        assert_eq!(p.preferences.excluded_companies, vec!["Excluded"]);
        assert_eq!(p.skills, vec!["Rust"]);
        assert_eq!(p.evidence_bank.entries.len(), 2);
        tokio::fs::write(&path, "{invalid").await.unwrap();
        assert!(refresh_resume(path.to_str().unwrap(), &config, &db)
            .await
            .is_err());
        assert_eq!(
            ProfileRepo::load(db.pool()).await.unwrap().unwrap().skills,
            vec!["Rust"]
        );
        tokio::fs::write(
            &path,
            r#"{"name":"Ada","email":"ada@example.com","skills":["Go"]}"#,
        )
        .await
        .unwrap();
        assert!(refresh_resume(path.to_str().unwrap(), &config, &db)
            .await
            .unwrap());
        let bank = EvidenceRepo::load_bank(db.pool()).await.unwrap();
        assert!(!bank.entries.iter().any(|e| e.claim.contains("Rust")));
        assert!(bank.entries.iter().any(|e| e.claim.contains("Go")));
        assert!(bank.entries.iter().any(|e| e.source.starts_with("github:")));
        tokio::fs::remove_file(path).await.unwrap();
    }

    #[tokio::test]
    async fn github_sync_handles_new_repos_events_cache_and_duplicates() {
        let db = Database::in_memory().await.unwrap();
        let p = UserProfile::new("Ada", "ada@example.com");
        ProfileRepo::save(db.pool(), &p).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for i in 0..6 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0; 8192];
                let n = socket.read(&mut buffer).await.unwrap();
                let request = String::from_utf8_lossy(&buffer[..n]);
                let response = if i == 2 || i == 3 {
                    assert!(request.to_lowercase().contains("if-none-match:"));
                    "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    let body = if i % 2 == 0 {
                        if i == 4 {
                            r#"[{"id":1,"full_name":"ada/new","fork":false,"language":"Go","pushed_at":"later"},{"id":2,"full_name":"ada/second","fork":true}]"#
                        } else {
                            r#"[{"id":1,"full_name":"ada/new","fork":false,"language":"Rust","pushed_at":"today"}]"#
                        }
                    } else {
                        r#"[{"id":"e1","actor":{"login":"ada"},"type":"PushEvent","repo":{"name":"ada/new"},"created_at":"today"}]"#
                    };
                    format!("HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
                };
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let mut config = AppConfig::default();
        config.monitoring.github_username = Some("ada".into());
        assert_eq!(sync_github(&config, &db, &api).await.unwrap(), 2);
        let first = EvidenceRepo::load_bank(db.pool()).await.unwrap();
        let key = format!("github:{}:ada:next_poll", p.id);
        LearningRepo::set_state(db.pool(), &key, "0").await.unwrap();
        assert_eq!(sync_github(&config, &db, &api).await.unwrap(), 0);
        LearningRepo::set_state(db.pool(), &key, "0").await.unwrap();
        assert_eq!(sync_github(&config, &db, &api).await.unwrap(), 2);
        let final_bank = EvidenceRepo::load_bank(db.pool()).await.unwrap();
        assert_eq!(final_bank.entries.len(), 3);
        for e in first.entries {
            assert!(final_bank.entries.iter().any(|f| f.id == e.id));
        }
        server.await.unwrap();
    }

    #[test]
    fn username_rejects_non_github_urls_and_paths() {
        assert_eq!(username("https://github.com/ada/").unwrap(), "ada");
        assert!(username("https://evil.test/ada").is_err());
        assert!(username("ada/repo").is_err());
    }
}

#[cfg(test)]
mod rate_limit_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[tokio::test]
    async fn rate_limit_persists_backoff_without_advancing_observations() {
        let db = Database::in_memory().await.unwrap();
        let profile = UserProfile::new("Ada", "ada@example.com");
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0; 4096];
            let bytes_read = socket.read(&mut buffer).await.unwrap();
            assert!(bytes_read > 0);
            socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 3600\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        });
        let mut config = AppConfig::default();
        config.monitoring.github_username = Some("ada".into());
        assert!(sync_github(&config, &db, &api).await.is_err());
        server.await.unwrap();
        // No listener now: a second call succeeds only if it respects persisted backoff.
        assert_eq!(sync_github(&config, &db, &api).await.unwrap(), 0);
        assert!(get_hired_store::repos::EvidenceRepo::all(db.pool())
            .await
            .unwrap()
            .is_empty());
    }
}
