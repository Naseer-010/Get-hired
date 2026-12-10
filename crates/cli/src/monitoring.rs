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
    /// Explicit opt-in to token-authorized private repository metadata and activity.
    pub github_private_enabled: bool,
    /// Inspect README, language breakdown, and root file names as observations, not authored claims.
    pub github_content_enabled: bool,
    /// Paginate authored commits on each observed repository, beyond the recent events feed.
    pub github_history_enabled: bool,
    /// Optional RFC3339 lower bound for authored commit history.
    pub github_history_since: Option<String>,
    /// Extra authorized owner/repo repositories (including contributions outside owned repositories).
    pub github_repositories: Vec<String>,
    /// Resume change checks run at this interval independently of GitHub/network polling.
    pub resume_check_seconds: u64,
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
            github_private_enabled: false,
            github_content_enabled: false,
            github_history_enabled: false,
            github_history_since: None,
            github_repositories: Vec::new(),
            resume_check_seconds: 5,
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
    if notices
        .iter()
        .any(|n| n.starts_with("Resume refreshed:") || n.starts_with("GitHub:"))
    {
        if let Some(profile) = ProfileRepo::load(db.pool()).await? {
            LearningRepo::rescore_unprepared(db.pool()).await?;
            generate_suggestions(db, &profile).await?;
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
    let content = crate::profile::read_resume_text(path).await?;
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
        "md" | "txt" | "pdf" | "docx" => {
            let llm = build_provider(&config.drafting_llm)?;
            crate::profile::parse_unstructured_profile(&content, llm.as_ref()).await?
        }
        _ => anyhow::bail!("Supported monitored resume formats: json, toml, md, txt, pdf, docx"),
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
    if LearningRepo::state(db.pool(), &format!("github:{}:api_backoff", profile.id))
        .await?
        .and_then(|s| s.parse::<u64>().ok())
        .is_some_and(|due| due > now)
    {
        return Ok(0);
    }

    if LearningRepo::state(db.pool(), &delay_key)
        .await?
        .and_then(|s| s.parse::<u64>().ok())
        .is_some_and(|due| due > now)
    {
        return Ok(0);
    }
    if config.monitoring.github_private_enabled {
        let token = token
            .as_ref()
            .context("github_private_enabled requires GITHUB_TOKEN")?;
        let identity: Value = client
            .get(format!("{api}/user"))
            .bearer_auth(token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        anyhow::ensure!(
            identity["login"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(&user)),
            "Private monitoring requires a token belonging to the configured GitHub account"
        );
    }
    let mut observed_repos = std::collections::HashSet::new();
    let mut next_poll = now + 60;
    let mut count = 0;
    let event_kind = if config.monitoring.github_private_enabled {
        "events"
    } else {
        "events/public"
    };
    for kind in ["repos", event_kind] {
        for page in 1..=config
            .monitoring
            .github_max_pages
            .clamp(1, if kind == "repos" { 100 } else { 3 })
        {
            let endpoint = if kind == "repos" && config.monitoring.github_private_enabled {
                format!("{api}/user/repos")
            } else {
                format!("{api}/users/{user}/{kind}")
            };
            let url = format!(
                "{endpoint}?per_page=100&page={page}{}",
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
                if kind != "repos"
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
                    observed_repos.insert(name.to_string());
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
                if kind != "repos"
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
    observed_repos.extend(config.monitoring.github_repositories.iter().cloned());
    if config.monitoring.github_content_enabled || config.monitoring.github_history_enabled {
        for repo in observed_repos {
            match inspect_repository(
                config,
                db,
                &client,
                api,
                &user,
                &profile,
                token.as_deref(),
                &repo,
            )
            .await
            {
                Ok(n) => count += n,
                Err(e) => {
                    tracing::warn!(repository=%repo,"Repository inspection deferred: {e:#}");
                    AuditRepo::log(
                        db.pool(),
                        "github_repository_error",
                        None,
                        Some(&serde_json::json!({"repository":repo,"error":e.to_string()})),
                    )
                    .await?;
                }
            }
        }
    }
    LearningRepo::set_state(db.pool(), &delay_key, &next_poll.to_string()).await?;
    Ok(count)
}

fn valid_repository(repo: &str) -> bool {
    let parts: Vec<_> = repo.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|s| {
            !s.is_empty()
                && *s != "."
                && *s != ".."
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
}

async fn github_json(
    client: &reqwest::Client,
    db: &Database,
    profile: &UserProfile,
    token: Option<&str>,
    url: &str,
) -> Result<Option<Value>> {
    let key = format!("github:{}:content:{url}", profile.id);
    let cached: Option<Value> = LearningRepo::state(db.pool(), &key)
        .await?
        .and_then(|s| serde_json::from_str(&s).ok());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let backoff_key = format!("github:{}:api_backoff", profile.id);
    anyhow::ensure!(
        !LearningRepo::state(db.pool(), &backoff_key)
            .await?
            .and_then(|s| s.parse::<u64>().ok())
            .is_some_and(|until| until > now),
        "GitHub API backoff active"
    );
    let mut request = client
        .get(url)
        .header("Accept", "application/vnd.github+json");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if let Some(etag) = cached.as_ref().and_then(|v| v["etag"].as_str()) {
        request = request.header("If-None-Match", etag);
    }
    let response = request.send().await?;
    if matches!(response.status().as_u16(), 403 | 429) {
        let reset = response
            .headers()
            .get("x-ratelimit-reset")
            .and_then(|s| s.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(now + 3600);
        let retry = response
            .headers()
            .get("retry-after")
            .and_then(|s| s.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(60);
        LearningRepo::set_state(db.pool(), &backoff_key, &reset.max(now + retry).to_string())
            .await?;
        anyhow::bail!("GitHub rate limit or permission denial; backing off");
    }
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(cached.map(|v| v["value"].clone()));
    }
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let response = response.error_for_status()?;
    let etag = response
        .headers()
        .get("etag")
        .and_then(|h| h.to_str().ok())
        .map(str::to_string);
    anyhow::ensure!(
        response.content_length().unwrap_or(0) <= 4 * 1024 * 1024,
        "GitHub response exceeds limit"
    );
    let bytes = response.bytes().await?;
    anyhow::ensure!(
        bytes.len() <= 4 * 1024 * 1024,
        "GitHub response exceeds limit"
    );
    let value: Value = serde_json::from_slice(&bytes)?;
    LearningRepo::set_state(
        db.pool(),
        &key,
        &serde_json::json!({"etag":etag,"value":value}).to_string(),
    )
    .await?;
    Ok(Some(value))
}

#[allow(clippy::too_many_arguments)]
async fn inspect_repository(
    config: &AppConfig,
    db: &Database,
    client: &reqwest::Client,
    api: &str,
    user: &str,
    profile: &UserProfile,
    token: Option<&str>,
    repo: &str,
) -> Result<usize> {
    anyhow::ensure!(valid_repository(repo), "Invalid GitHub owner/repo: {repo}");
    // An available token is not consent to collect private content.
    if !config.monitoring.github_private_enabled {
        let metadata = github_json(client, db, profile, token, &format!("{api}/repos/{repo}"))
            .await?
            .context("Repository is unavailable")?;
        anyhow::ensure!(
            metadata["private"].as_bool() != Some(true),
            "Private repository requires github_private_enabled=true"
        );
    }
    let mut count = 0;
    if config.monitoring.github_content_enabled {
        use base64::Engine;
        for kind in ["readme", "languages", "contents"] {
            let Some(value) = github_json(
                client,
                db,
                profile,
                token,
                &format!("{api}/repos/{repo}/{kind}"),
            )
            .await?
            else {
                continue;
            };
            let details = match kind {
                "readme" => {
                    let content = value["content"].as_str().unwrap_or("").replace('\n', "");
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(content)
                        .context("Invalid GitHub README encoding")?;
                    String::from_utf8_lossy(&bytes)
                        .chars()
                        .take(16000)
                        .collect::<String>()
                }
                "contents" => value
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v["name"].as_str())
                            .take(200)
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default(),
                _ => value.to_string(),
            };
            if details.is_empty() {
                continue;
            }
            let source = format!("github:{user}:content:{repo}:{kind}");
            let evidence=Evidence::new(EvidenceCategory::OpenSource,
                format!("Repository {repo} {kind} content observed; repository content alone does not establish personal authorship or proficiency."),source.clone())
                .with_details(format!("Source: https://github.com/{repo} | {details}"));
            if LearningRepo::observe(
                db.pool(),
                &format!("{}:{source}", profile.id),
                &details,
                &evidence,
            )
            .await?
            {
                count += 1;
            }
        }
    }
    if config.monitoring.github_history_enabled {
        let cursor_key = format!(
            "github:{}:history-cursor:{repo}:{}",
            profile.id,
            config
                .monitoring
                .github_history_since
                .as_deref()
                .unwrap_or("all")
        );
        let cursor = LearningRepo::state(db.pool(), &cursor_key)
            .await?
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let budget = config.monitoring.github_max_pages.clamp(1, 100);
        let pages = if cursor > 1 && budget > 1 {
            std::iter::once(1)
                .chain(cursor..cursor.saturating_add(budget - 1))
                .collect::<Vec<_>>()
        } else {
            (cursor..cursor.saturating_add(budget)).collect::<Vec<_>>()
        };
        for page in pages {
            let mut url = reqwest::Url::parse(&format!("{api}/repos/{repo}/commits"))?;
            url.query_pairs_mut()
                .append_pair("author", user)
                .append_pair("per_page", "100")
                .append_pair("page", &page.to_string());
            if let Some(since) = &config.monitoring.github_history_since {
                url.query_pairs_mut().append_pair("since", since);
            }
            let Some(value) = github_json(client, db, profile, token, url.as_str()).await? else {
                break;
            };
            let items = value
                .as_array()
                .context("Commit history was not an array")?;
            for item in items {
                // GitHub author login provides account attribution; do not trust a commit's free-text name.
                if !item["author"]["login"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(user))
                {
                    continue;
                }
                let Some(sha) = item["sha"].as_str() else {
                    continue;
                };
                let source = format!("github:{user}:commit:{repo}:{sha}");
                let claim = format!(
                    "GitHub attributes commit {sha} in {repo} to {user} on {}.",
                    item["commit"]["author"]["date"]
                        .as_str()
                        .unwrap_or("unknown date")
                );
                let evidence = Evidence::new(EvidenceCategory::OpenSource, claim, source.clone())
                    .with_details(item.to_string());
                if LearningRepo::observe(
                    db.pool(),
                    &format!("{}:{source}", profile.id),
                    &item.to_string(),
                    &evidence,
                )
                .await?
                {
                    count += 1;
                }
            }
            if items.len() < 100 {
                LearningRepo::set_state(db.pool(), &cursor_key, "1").await?;
                break;
            }
            if page > 1 || cursor == 1 {
                LearningRepo::set_state(
                    db.pool(),
                    &cursor_key,
                    &page.saturating_add(1).to_string(),
                )
                .await?;
            }
        }
    }
    Ok(count)
}

async fn generate_suggestions(db: &Database, profile: &UserProfile) -> Result<()> {
    let id = profile.id.to_string();
    let skills = profile
        .skills
        .iter()
        .map(|s| s.to_lowercase())
        .collect::<std::collections::HashSet<_>>();
    for skill in &profile.rubric.required_skills {
        if !skills.contains(&skill.to_lowercase()) {
            LearningRepo::suggest(db.pool(),&id,&format!("skill-gap:{}",skill.to_lowercase()),
                &format!("Your target rubric requires {skill}, but the resume does not list it. Add source-backed experience if you have it, or consider a project demonstrating this skill.")).await?;
        }
    }
    let bank = get_hired_store::repos::EvidenceRepo::load_bank(db.pool()).await?;
    let recent = bank
        .entries
        .iter()
        .filter(|e| e.source.starts_with("github:"))
        .take(20)
        .collect::<Vec<_>>();
    for e in recent {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        e.claim.hash(&mut hash);
        e.details.hash(&mut hash);
        LearningRepo::suggest(db.pool(),&id,&format!("highlight:{}:{:x}",e.id,hash.finish()),
            &format!("Review this new project evidence for your next application: {} Check authorship and impact before making achievement claims. Source: {}",e.claim,e.source)).await?;
    }
    if !profile.skills.is_empty() {
        LearningRepo::suggest(db.pool(),&id,&format!("resume-skills:{}",profile.skills.join(",")),
            &format!("Profile refreshed with {}. Fresh opportunities will be scored using this evidence; highlight the projects that demonstrate these skills.",profile.skills.join(", "))).await?;
    }
    Ok(())
}

/// Deliver durable suggestions after successful processing; failed sends remain pending for retry.
async fn deliver_suggestions(config: &AppConfig, db: &Database) -> Result<()> {
    if !config.telegram.enabled {
        return Ok(());
    }
    let (Some(token), Some(chat)) = (&config.telegram.bot_token, config.telegram.chat_id) else {
        return Ok(());
    };
    let Some(profile) = ProfileRepo::load(db.pool()).await? else {
        return Ok(());
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    for suggestion in LearningRepo::pending_suggestions(db.pool(), &profile.id.to_string())
        .await?
        .into_iter()
        .take(10)
    {
        let response:Value=client.post(format!("https://api.telegram.org/bot{token}/sendMessage"))
            .json(&serde_json::json!({"chat_id":chat,"text":suggestion.message.chars().take(3900).collect::<String>()}))
            .send().await?.error_for_status()?.json().await?;
        anyhow::ensure!(
            response["ok"] == true,
            "Telegram declined suggestion delivery"
        );
        LearningRepo::mark_delivered(db.pool(), suggestion.id).await?;
    }
    Ok(())
}

pub fn spawn(config: AppConfig, db: Database) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        use notify::Watcher;
        let (tx, mut events) = tokio::sync::mpsc::channel(32);
        let paths = config
            .monitoring
            .resume_paths
            .iter()
            .map(|p| std::path::absolute(p).unwrap_or_else(|_| std::path::PathBuf::from(p)))
            .collect::<Vec<_>>();
        let watched = paths.clone();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if let Ok(event) = event {
                    if event.paths.iter().any(|p| watched.iter().any(|w| p == w)) {
                        let _ = tx.try_send(());
                    }
                }
            })
            .ok();
        if let Some(watcher) = watcher.as_mut() {
            let directories = paths
                .iter()
                .filter_map(|p| p.parent())
                .collect::<std::collections::HashSet<_>>();
            for directory in directories {
                if let Err(e) = watcher.watch(directory, notify::RecursiveMode::NonRecursive) {
                    tracing::warn!(path=%directory.display(),"Resume file watcher unavailable; using polling: {e}");
                }
            }
        }
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(
            config.monitoring.interval_seconds.max(60),
        ));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut resume_timer = tokio::time::interval(std::time::Duration::from_secs(
            config.monitoring.resume_check_seconds.max(2),
        ));
        resume_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _=timer.tick()=> {
                    match poll(&config,&db).await {
                        Ok(notices)=>for notice in notices {tracing::info!("{notice}");},
                        Err(e)=>tracing::warn!("Profile monitoring failed: {e:#}"),
                    }
                }
                _=resume_timer.tick()=>{ refresh_watched_resumes(&config,&db).await; }
                Some(())=events.recv()=> {
                    // Atomic-save editor events can arrive in a burst; coalesce before parsing.
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    while events.try_recv().is_ok() {}
                    refresh_watched_resumes(&config,&db).await;
                }
            }
            if let Err(e) = deliver_suggestions(&config, &db).await {
                tracing::warn!("Suggestion delivery deferred: {e:#}");
            }
        }
    })
}

async fn refresh_watched_resumes(config: &AppConfig, db: &Database) {
    let mut changed = false;
    for path in &config.monitoring.resume_paths {
        match refresh_resume(path, config, db).await {
            Ok(true) => {
                changed = true;
                tracing::info!("Resume refreshed: {path}");
            }
            Ok(false) => {}
            Err(e) => tracing::warn!("Resume refresh deferred for {path}: {e:#}"),
        }
    }
    if changed {
        if let Ok(Some(profile)) = ProfileRepo::load(db.pool()).await {
            if let Err(e) = generate_suggestions(db, &profile).await {
                tracing::warn!("Suggestion preparation failed: {e:#}");
            }
        }
    }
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
        assert!(valid_repository("ada/engine-rs"));
        assert!(!valid_repository("../secret"));
        assert!(!valid_repository("ada/repo?token=secret"));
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

#[cfg(test)]
mod repository_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[tokio::test]
    async fn inspects_content_and_only_attributes_author_verified_commits() {
        let db = Database::in_memory().await.unwrap();
        let profile = UserProfile::new("Ada", "ada@example.com");
        ProfileRepo::save(db.pool(), &profile).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let bodies = [
                r#"{"private":false}"#,
                r#"{"content":"IyBSdXN0IGVuZ2luZQ=="}"#,
                r#"{"Rust":900}"#,
                r#"[{"name":"Cargo.toml"}]"#,
                r#"[{"sha":"abc","author":{"login":"ada"},"commit":{"author":{"date":"2026-12-01"},"message":"Add engine"}},{"sha":"not-ada","author":{"login":"someone-else"},"commit":{"author":{"name":"ada"}}}]"#,
            ];
            for body in bodies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = [0; 4096];
                let read = socket.read(&mut buffer).await.unwrap();
                assert!(read > 0);
                let response=format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len());
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let mut config = AppConfig::default();
        config.monitoring.github_content_enabled = true;
        config.monitoring.github_history_enabled = true;
        let count = inspect_repository(
            &config,
            &db,
            &reqwest::Client::new(),
            &api,
            "ada",
            &profile,
            None,
            "ada/engine",
        )
        .await
        .unwrap();
        assert_eq!(count, 4);
        server.await.unwrap();
        let bank = get_hired_store::repos::EvidenceRepo::load_bank(db.pool())
            .await
            .unwrap();
        assert!(bank.entries.iter().any(|e| e
            .details
            .as_deref()
            .is_some_and(|d| d.contains("# Rust engine"))));
        assert!(bank.entries.iter().any(|e| e.source.ends_with(":abc")));
        assert!(!bank.entries.iter().any(|e| e.source.ends_with(":not-ada")));
    }
    #[tokio::test]
    async fn private_content_requires_explicit_opt_in_even_with_available_token() {
        let db = Database::in_memory().await.unwrap();
        let profile = UserProfile::new("Ada", "ada@example.com");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 4096];
            let read = socket.read(&mut buf).await.unwrap();
            assert!(read > 0);
            let body = r#"{"private":true}"#;
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        });
        let error = inspect_repository(
            &AppConfig::default(),
            &db,
            &reqwest::Client::new(),
            &api,
            "ada",
            &profile,
            Some("available-token"),
            "ada/private",
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("github_private_enabled"));
        server.await.unwrap();
        assert!(get_hired_store::repos::EvidenceRepo::load_bank(db.pool())
            .await
            .unwrap()
            .entries
            .is_empty());
    }
}

#[cfg(test)]
mod backfill_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[tokio::test]
    async fn history_cursor_continues_beyond_one_poll_budget() {
        let db = Database::in_memory().await.unwrap();
        let profile = UserProfile::new("Ada", "ada@example.com");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for step in 0..4 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                let request = String::from_utf8_lossy(&buf[..n]);
                let body = if step % 2 == 0 {
                    r#"{"private":false}"#.to_string()
                } else if step == 1 {
                    assert!(request.contains("page=1"));
                    serde_json::json!((0..100).map(|i|serde_json::json!({"sha":format!("sha{i}"),"author":{"login":"ada"},"commit":{"author":{"date":"today"}}})).collect::<Vec<_>>()).to_string()
                } else {
                    assert!(request.contains("page=2"));
                    r#"[{"sha":"oldest","author":{"login":"ada"},"commit":{"author":{"date":"past"}}}]"#.to_string()
                };
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            }
        });
        let mut config = AppConfig::default();
        config.monitoring.github_history_enabled = true;
        config.monitoring.github_max_pages = 1;
        let client = reqwest::Client::new();
        assert_eq!(
            inspect_repository(
                &config,
                &db,
                &client,
                &api,
                "ada",
                &profile,
                None,
                "ada/engine"
            )
            .await
            .unwrap(),
            100
        );
        assert_eq!(
            inspect_repository(
                &config,
                &db,
                &client,
                &api,
                "ada",
                &profile,
                None,
                "ada/engine"
            )
            .await
            .unwrap(),
            1
        );
        server.await.unwrap();
        assert_eq!(
            LearningRepo::state(
                db.pool(),
                &format!("github:{}:history-cursor:ada/engine:all", profile.id)
            )
            .await
            .unwrap()
            .as_deref(),
            Some("1")
        );
    }
}
