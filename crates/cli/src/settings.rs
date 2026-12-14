//! Native first-run setup and typed, non-destructive settings editing.
//! These prompts configure this harness and its model endpoints; they never start a coding agent.
use crate::config::AppConfig;
use anyhow::{Context, Result};
use get_hired_core::profile::{Education, Experience, Project, UserProfile};
use get_hired_llm::config::{LlmConfig, LlmRole};
use get_hired_store::{repos::ProfileRepo, Database};
use serde_json::Value;
use std::{
    io::{self, IsTerminal, Write},
    path::Path,
};

#[path = "ollama.rs"]
pub mod ollama;

/// Prompt transport is independent of the wizard so scripted tests never need a terminal.
pub trait Prompter {
    fn ask(&mut self, label: &str, default: Option<&str>) -> Result<String>;
    fn secret(&mut self, label: &str) -> Result<String>;

    fn model_id(&mut self, label: &str, suggested: &str) -> Result<String> {
        self.ask(label, Some(suggested))
    }

    fn choose(&mut self, label: &str, choices: &[(&str, &str)], default: &str) -> Result<String> {
        for (value, description) in choices {
            println!("  {value}  {description}");
        }
        println!();
        self.ask(label, Some(default))
    }
}
pub struct TerminalPrompt;
impl Prompter for TerminalPrompt {
    fn ask(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        prompt(label, default)
    }
    fn secret(&mut self, label: &str) -> Result<String> {
        prompt_secret(label)
    }

    fn model_id(&mut self, label: &str, suggested: &str) -> Result<String> {
        if !crate::terminal_ui::is_interactive() {
            return self.ask(label, Some(suggested));
        }
        let current = format!("Use {suggested}");
        match self
            .choose(
                label,
                &[("default", &current), ("custom", "Enter a model ID")],
                "default",
            )?
            .as_str()
        {
            "custom" => self.ask(label, Some(suggested)),
            _ => Ok(suggested.to_string()),
        }
    }

    fn choose(&mut self, label: &str, choices: &[(&str, &str)], default: &str) -> Result<String> {
        if !crate::terminal_ui::is_interactive() {
            for (value, description) in choices {
                println!("  {value}  {description}");
            }
            return self.ask(label, Some(default));
        }
        let initial = choices
            .iter()
            .position(|(value, _)| *value == default)
            .unwrap_or(0);
        crate::terminal_ui::choose(label, choices, initial)?
            .map(|index| choices[index].0.to_owned())
            .context("Setup cancelled; completed sections are saved")
    }
}

pub fn prompt(label: &str, default: Option<&str>) -> Result<String> {
    match default.filter(|s| !s.is_empty()) {
        Some(value) => print!("{label} [{value}]: "),
        None => print!("{label}: "),
    }
    io::stdout().flush()?;
    let input = if crate::terminal_ui::is_interactive() {
        crate::terminal_ui::read_field(false)?
    } else {
        let mut input = String::new();
        anyhow::ensure!(io::stdin().read_line(&mut input)?>0,"Input closed; setup stopped. Saved sections are retained. Run setup again from a terminal to continue.");
        input
    };
    let input = input.trim();
    if input.eq_ignore_ascii_case("/cancel") {
        anyhow::bail!("Setup cancelled; saved sections are retained");
    }
    Ok(if input.is_empty() {
        default.unwrap_or("").to_string()
    } else {
        input.to_string()
    })
}

pub fn prompt_secret(label: &str) -> Result<String> {
    if !io::stdin().is_terminal() {
        return prompt(label, None);
    }
    print!("{label} (hidden; Enter keeps an existing value): ");
    io::stdout().flush()?;
    crate::terminal_ui::read_field(true)
}

fn bool_input(value: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" | "true" | "1" => Ok(true),
        "n" | "no" | "false" | "0" => Ok(false),
        _ => anyhow::bail!("Enter yes or no"),
    }
}
fn ask_bool(p: &mut dyn Prompter, label: &str, current: bool) -> Result<bool> {
    bool_input(&p.choose(
        label,
        &[("yes", "Yes"), ("no", "No")],
        if current { "yes" } else { "no" },
    )?)
}
fn list(value: &str) -> Vec<String> {
    if value.trim() == "-" {
        return vec![];
    }
    value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}
fn ask_list(p: &mut dyn Prompter, label: &str, current: &[String]) -> Result<Vec<String>> {
    Ok(list(&p.ask(label, Some(&current.join(", ")))?))
}
fn optional(value: String) -> Option<String> {
    (!value.is_empty() && value != "-").then_some(value)
}
fn ask_optional(
    p: &mut dyn Prompter,
    label: &str,
    current: Option<&str>,
) -> Result<Option<String>> {
    Ok(optional(p.ask(label, current)?))
}
fn number<T: std::str::FromStr>(text: &str, label: &str) -> Result<T> {
    text.parse()
        .map_err(|_| anyhow::anyhow!("{label} requires a valid number"))
}
fn ask_u32(p: &mut dyn Prompter, label: &str, current: u32) -> Result<u32> {
    number(&p.ask(label, Some(&current.to_string()))?, label)
}

fn secret_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    let compact = key.replace(['_', '-'], "");
    key.contains("secret")
        || key.contains("password")
        || key.contains("credential")
        || key.ends_with("_key")
        || matches!(
            compact.as_str(),
            "token"
                | "bottoken"
                | "refreshtoken"
                | "accesstoken"
                | "idtoken"
                | "bearertoken"
                | "apikey"
                | "apikeys"
                | "authorization"
                | "privatekey"
        )
}

fn redact(value: &mut Value, key: &str) {
    if secret_key(key) && !value.is_null() {
        *value = Value::String("***redacted***".into());
        return;
    }
    match value {
        Value::Object(map) => {
            for (name, value) in map {
                if key == "env" && !value.is_null() {
                    *value = Value::String("***redacted***".into());
                } else {
                    redact(value, name);
                }
            }
        }
        Value::Array(values) => {
            if key == "args" {
                *value = serde_json::json!(["***arguments redacted***"]);
            } else {
                for value in values {
                    redact(value, key);
                }
            }
        }
        Value::String(text) => {
            if let Ok(mut url) = reqwest::Url::parse(text.as_str()) {
                if !matches!(url.scheme(), "http" | "https") {
                    return;
                }
                if !url.username().is_empty() || url.password().is_some() {
                    let _ = url.set_username("redacted");
                    let _ = url.set_password(Some("redacted"));
                }
                if url.query_pairs().any(|(k, _)| secret_key(&k)) {
                    url.set_query(Some("redacted"));
                }
                *text = url.to_string();
            }
        }
        _ => {}
    }
}
fn lookup<'a>(root: &'a Value, key: &str) -> Result<&'a Value> {
    let mut value = root;
    for part in key.split('.') {
        value = if let Value::Array(array) = value {
            array.get(number::<usize>(part, "Array index")?)
        } else {
            value.get(part)
        }
        .with_context(|| {
            format!("Unknown setting {key}; use settings show to inspect available keys")
        })?;
    }
    Ok(value)
}
/// Redact credentials even when the requested key itself is a secret or a whole nested object.
pub fn show(config: &AppConfig, key: Option<&str>) -> Result<String> {
    let root = serde_json::to_value(config)?;
    let mut value = match key {
        Some(key) => lookup(&root, key)?.clone(),
        None => root,
    };
    redact(
        &mut value,
        key.and_then(|k| k.rsplit('.').next()).unwrap_or(""),
    );
    Ok(serde_json::to_string_pretty(&value)?)
}
fn assign(root: &mut Value, key: &str, value: Value) -> Result<()> {
    let mut parts = key.split('.').peekable();
    let mut cursor = root;
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            if let Value::Array(array) = cursor {
                let index = number::<usize>(part, "Array index")?;
                *array
                    .get_mut(index)
                    .context("Array index is out of bounds")? = value;
            } else {
                *cursor
                    .get_mut(part)
                    .with_context(|| format!("Unknown setting {key}"))? = value;
            }
            return Ok(());
        }
        cursor = if let Value::Array(array) = cursor {
            array.get_mut(number::<usize>(part, "Array index")?)
        } else {
            cursor.get_mut(part)
        }
        .with_context(|| format!("Unknown setting {key}"))?;
    }
    anyhow::bail!("A setting key is required")
}
fn typed_value(existing: &Value, raw: &str) -> Result<Value> {
    if raw == "null" {
        return Ok(Value::Null);
    }
    if matches!(existing, Value::String(_)) {
        return Ok(Value::String(raw.to_string()));
    }
    if existing.is_null() {
        return Ok(serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string())));
    }
    // JSON supports arrays, maps, booleans, numbers and null, without evaluating input.
    let parsed: Value = serde_json::from_str(raw).context(
        "Use JSON values for booleans/numbers/lists, e.g. true, 15, [\"rust\",\"backend\"]",
    )?;
    if existing.is_boolean() {
        anyhow::ensure!(parsed.is_boolean(), "This setting requires true or false");
    }
    if existing.is_number() {
        anyhow::ensure!(parsed.is_number(), "This setting requires a number");
    }
    if existing.is_array() {
        anyhow::ensure!(parsed.is_array(), "This setting requires a JSON array");
    }
    if existing.is_object() {
        anyhow::ensure!(parsed.is_object(), "This setting requires a JSON object");
    }
    Ok(parsed)
}
fn validate(config: &AppConfig) -> Result<()> {
    config.validate()?;
    for cfg in [
        &config.scoring_llm,
        &config.drafting_llm,
        &config.embedding_llm,
    ] {
        get_hired_llm::build_provider(cfg)?;
    }
    anyhow::ensure!(
        config.scoring_llm.role == LlmRole::Scoring
            && config.drafting_llm.role == LlmRole::Drafting
            && config.embedding_llm.role == LlmRole::Embedding,
        "Model roles must match their scoring/drafting/embedding settings section"
    );
    for cfg in [
        &config.scoring_llm,
        &config.drafting_llm,
        &config.embedding_llm,
    ] {
        if let Some(endpoint) = &cfg.base_url {
            let url = reqwest::Url::parse(endpoint).context("Invalid model endpoint URL")?;
            anyhow::ensure!(
                matches!(url.scheme(), "http" | "https"),
                "Model endpoints require HTTP or HTTPS"
            );
        }
    }
    for (name, cron) in [
        ("discovery", &config.schedule.discover_cron),
        ("tracking", &config.schedule.track_cron),
        ("digest", &config.schedule.digest_cron),
    ] {
        anyhow::ensure!(
            cron.split_whitespace().count() == 6,
            "{name} schedule needs six fields: seconds minutes hours day month weekday"
        );
    }
    Ok(())
}

/// Apply a typed dotted setting. Active databases must be migrated deliberately outside chat/settings.
pub async fn set(config: &mut AppConfig, path: &Path, key: &str, value: &str) -> Result<()> {
    anyhow::ensure!(!matches!(key,"database_path"|"data_dir"),"Changing the live database/data directory in settings is unsafe. Stop the service and migrate the config/data together before restarting.");
    if key == "auto_approve_sources" {
        anyhow::ensure!(value.trim() == "[]", "Automatic approval cannot be enabled");
    }
    if key == "safety.auto_submit" {
        anyhow::ensure!(
            value.trim() == "false",
            "Application submission requires human approval"
        );
    }
    let before = serde_json::to_value(&*config)?;
    let old = lookup(&before, key)?;
    let parsed = typed_value(old, value)?;
    let mut next_value = before;
    assign(&mut next_value, key, parsed.clone())?;
    let mut next: AppConfig = serde_json::from_value(next_value)
        .context("Value has the wrong type or range for this setting")?;
    if key == "dry_run" {
        next.safety.dry_run = next.dry_run;
    }
    if key == "safety.dry_run" {
        next.dry_run = next.safety.dry_run;
    }
    persist(config, next, path, Some(key))?;
    println!("Saved {key}. Chat uses the updated setting now; a running service reloads configuration automatically.");
    Ok(())
}

fn merge_diff(raw: &mut toml::Value, before: &toml::Value, after: &toml::Value) {
    match (before, after) {
        (toml::Value::Table(before), toml::Value::Table(after)) => {
            if !raw.is_table() {
                *raw = toml::Value::Table(Default::default());
            }
            let raw = raw.as_table_mut().expect("table set above");
            for (key, value) in after {
                match before.get(key) {
                    Some(old) if old == value => {}
                    Some(old) => merge_diff(
                        raw.entry(key.clone()).or_insert_with(|| old.clone()),
                        old,
                        value,
                    ),
                    None => {
                        raw.insert(key.clone(), value.clone());
                    }
                }
            }
            for key in before.keys().filter(|key| !after.contains_key(*key)) {
                raw.remove(key);
            }
        }
        _ => {
            if before != after {
                *raw = after.clone();
            }
        }
    }
}
fn force_leaf(raw: &mut toml::Value, after: &toml::Value, key: &str) -> Result<()> {
    let parts: Vec<_> = key.split('.').collect();
    let mut target = raw;
    let mut source = after;
    for (index, part) in parts.iter().enumerate() {
        if source.is_array() {
            // Preserve TOML array-of-table ordering by replacing the selected collection.
            anyhow::bail!("Edit arrays as a whole setting, e.g. settings set mcp.servers '[...]'");
        }
        if source.get(*part).is_none() && index + 1 == parts.len() {
            if let Some(table) = target.as_table_mut() {
                table.remove(*part);
            }
            return Ok(());
        }
        source = source
            .get(*part)
            .with_context(|| format!("Setting {key} is unset"))?;
        if !target.is_table() {
            *target = toml::Value::Table(Default::default());
        }
        let table = target.as_table_mut().expect("table set above");
        if index + 1 == parts.len() {
            table.insert((*part).to_string(), source.clone());
            return Ok(());
        }
        target = table
            .entry((*part).to_string())
            .or_insert_with(|| toml::Value::Table(Default::default()));
    }
    Ok(())
}
fn write_private(path: &Path, content: &str) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".get-hired-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| -> Result<()> {
        let mut file = options.open(&temporary)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)?;
        #[cfg(unix)]
        std::fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}
pub(crate) fn persist(
    config: &mut AppConfig,
    next: AppConfig,
    path: &Path,
    force: Option<&str>,
) -> Result<()> {
    validate(&next)?;
    anyhow::ensure!(
        !next.safety.auto_submit || next.safety.auto_submit == config.safety.auto_submit,
        "Automatic application submission cannot be enabled"
    );
    anyhow::ensure!(
        next.auto_approve_sources.is_empty()
            || next.auto_approve_sources == config.auto_approve_sources,
        "Automatic approvals cannot be enabled"
    );
    let before = toml::Value::try_from(&*config)?;
    let after = toml::Value::try_from(&next)?;
    let mut raw = if path.exists() {
        toml::from_str::<toml::Value>(&std::fs::read_to_string(path)?)?
    } else {
        after.clone()
    };
    merge_diff(&mut raw, &before, &after);
    if let Some(key) = force {
        force_leaf(&mut raw, &after, key)?;
    }
    write_private(path, &toml::to_string_pretty(&raw)?)?;
    *config = next;
    Ok(())
}

pub async fn setup(config: &mut AppConfig, path: &Path, section: Option<&str>) -> Result<()> {
    setup_with_prompt(config, path, section, &mut TerminalPrompt).await
}
pub async fn setup_with_prompt(
    config: &mut AppConfig,
    path: &Path,
    section: Option<&str>,
    p: &mut dyn Prompter,
) -> Result<()> {
    println!();
    crate::terminal_ui::write_setup_heading(&mut io::stdout(), "Get Hired / Setup")?;
    println!("  Enter  keep the suggested value\n  -      clear an optional field\n  /cancel  exit with completed sections saved\n");
    let section = match section {
        Some("menu") => p.choose(
            "Choose a setup section",
            &[
                ("1", "Models"),
                ("2", "Profile"),
                ("3", "Discovery sources"),
                ("4", "Schedule"),
                ("5", "Safety"),
                ("6", "Profile monitoring"),
                ("7", "Telegram"),
                ("8", "Gmail"),
                ("9", "All sections"),
            ],
            "1",
        )?,
        Some(section) => section.to_string(),
        None => "all".to_string(),
    };
    let sections = match section.to_ascii_lowercase().as_str() {
        "1" | "model" | "models" => vec!["models"],
        "2" | "profile" => vec!["profile"],
        "3" | "sources" => vec!["sources"],
        "4" | "schedule" => vec!["schedule"],
        "5" | "safety" => vec!["safety"],
        "6" | "monitoring" => vec!["monitoring"],
        "7" | "telegram" | "channels" => vec!["telegram"],
        "8" | "gmail" => vec!["gmail"],
        "onboarding" => vec!["models", "profile", "mode"],
        "integrations" => vec!["gmail", "telegram"],
        "9" | "all" => vec!["models", "profile", "sources", "monitoring", "schedule", "safety", "gmail", "telegram"],
        other => anyhow::bail!("Unknown setup section {other}. Use models, profile, sources, schedule, safety, monitoring, gmail, or telegram."),
    };
    for (index, section) in sections.iter().copied().enumerate() {
        let title = match section {
            "models" => "Models",
            "profile" => "Profile",
            "sources" => "Discovery sources",
            "schedule" => "Schedule",
            "safety" => "Safety",
            "mode" => "Delivery mode",
            "monitoring" => "Profile monitoring",
            "gmail" => "Gmail (optional)",
            "telegram" => "Telegram (optional)",
            _ => unreachable!(),
        };
        println!();
        let heading = if sections.len() > 1 {
            format!("{} of {}  {title}", index + 1, sections.len())
        } else {
            title.to_string()
        };
        crate::terminal_ui::write_setup_heading(&mut io::stdout(), &heading)?;
        match section {
            "models" => setup_models(config, path, p).await?,
            "profile" => setup_profile(config, path, p).await?,
            "sources" => setup_sources(config, path, p)?,
            "schedule" => setup_schedule(config, path, p)?,
            "safety" => setup_safety(config, path, p)?,
            "mode" => {
                let mut next = config.clone();
                next.dry_run = p.choose(
                    "Choose how approved actions are delivered",
                    &[
                        (
                            "dry",
                            "Dry run · search real jobs and simulate approved sends",
                        ),
                        ("live", "Live · send or submit only after your approval"),
                    ],
                    if config.dry_run || config.safety.dry_run {
                        "dry"
                    } else {
                        "live"
                    },
                )? == "dry";
                next.safety.dry_run = next.dry_run;
                persist(config, next, path, None)?;
            }
            "monitoring" => setup_monitoring(config, path, p)?,
            "gmail" => setup_gmail(config, path, p).await?,
            "telegram" => {
                println!("Telegram connects your approval cards and controls.");
                if ask_bool(p, "Link Telegram now?", false)? {
                    crate::link::telegram(config, path, None).await?;
                }
            }
            _ => unreachable!(),
        }
    }
    println!("\nSetup saved to {}", path.display());
    Ok(())
}

async fn setup_gmail(config: &mut AppConfig, path: &Path, p: &mut dyn Prompter) -> Result<()> {
    println!("Create a Google Desktop OAuth client with Gmail API access. Credentials stay in your protected config.");
    if !ask_bool(
        p,
        "Configure Gmail email delivery and reply tracking now?",
        false,
    )? {
        return Ok(());
    }
    let mut next = config.clone();
    let client_id = p.ask(
        "Google Desktop OAuth client ID",
        next.gmail.client_id.as_deref(),
    )?;
    anyhow::ensure!(
        !client_id.trim().is_empty(),
        "A Gmail OAuth client ID is required"
    );
    if next.gmail.client_id.as_deref() != Some(client_id.as_str()) {
        next.gmail.refresh_token = None;
    }
    next.gmail.client_id = Some(client_id);
    let secret = p.secret("Google OAuth client secret")?;
    if !secret.is_empty() {
        next.gmail.client_secret = Some(secret);
    }
    anyhow::ensure!(
        next.gmail
            .client_secret
            .as_ref()
            .is_some_and(|s| !s.is_empty()),
        "A Gmail OAuth client secret is required"
    );
    let email = p.ask("Gmail sender address", next.gmail.sender_email.as_deref())?;
    anyhow::ensure!(email.contains('@'), "Enter a valid Gmail sender address");
    if !next
        .gmail
        .sender_email
        .as_ref()
        .is_some_and(|saved| saved.eq_ignore_ascii_case(&email))
        || next.gmail.client_secret != config.gmail.client_secret
    {
        next.gmail.refresh_token = None;
    }
    next.gmail.sender_email = Some(email);
    next.gmail.enabled &= next.gmail.refresh_token.is_some();
    persist(config, next, path, None)?;
    if ask_bool(p, "Generate a Google consent link now?", true)? {
        let client = get_hired_outreach::GmailClient::new(config.gmail.clone())?;
        let token = client.run_local_oauth_flow().await?;
        let mut next = config.clone();
        next.gmail.refresh_token = Some(token);
        next.gmail.enabled = true;
        persist(config, next, path, None)?;
        println!("Gmail authorized. Delivery still requires approval and respects dry-run.");
    } else {
        println!("Gmail client saved. Run /connect gmail later to authorize.");
    }
    Ok(())
}

fn role_names(role: &str) -> Result<Vec<&'static str>> {
    match role.to_ascii_lowercase().as_str() {
        "scoring" | "score" => Ok(vec!["scoring"]),
        "drafting" | "chat" | "draft" => Ok(vec!["drafting"]),
        "embedding" | "embeddings" | "embed" => Ok(vec!["embedding"]),
        "both" | "chat-models" => Ok(vec!["scoring", "drafting"]),
        "all" => Ok(vec!["scoring", "drafting", "embedding"]),
        _ => anyhow::bail!("Model role must be scoring, drafting, embedding, both, or all"),
    }
}
fn model_config_mut<'a>(config: &'a mut AppConfig, role: &str) -> &'a mut LlmConfig {
    match role {
        "scoring" => &mut config.scoring_llm,
        "embedding" => &mut config.embedding_llm,
        _ => &mut config.drafting_llm,
    }
}
fn model_config<'a>(config: &'a AppConfig, role: &str) -> &'a LlmConfig {
    match role {
        "scoring" => &config.scoring_llm,
        "embedding" => &config.embedding_llm,
        _ => &config.drafting_llm,
    }
}
fn model_default(provider: &str, role: &str) -> &'static str {
    match (provider, role) {
        ("ollama", "embedding") => "qwen3-embedding:0.6b",
        ("ollama", _) => "qwen2.5:14b-instruct",
        ("faux", _) => "faux",
        ("openai", "embedding") => "text-embedding-3-small",
        ("openai", _) => "gpt-4o-mini",
        ("anthropic", _) => "claude-sonnet-4-5",
        ("gemini" | "gemini-native", "embedding") => "gemini-embedding-001",
        ("gemini" | "gemini-native", _) => "gemini-2.5-flash",
        ("openrouter", _) => "openai/gpt-4o-mini",
        _ => "",
    }
}
fn provider_supported(provider: &str) -> bool {
    matches!(
        provider,
        "ollama"
            | "openai"
            | "openrouter"
            | "anthropic"
            | "gemini"
            | "gemini-native"
            | "openai-compatible"
            | "faux"
    )
}
async fn configure_model(
    config: &mut AppConfig,
    role: &str,
    provider: &str,
    p: &mut dyn Prompter,
) -> Result<()> {
    anyhow::ensure!(
        provider_supported(provider),
        "Unsupported provider {provider}"
    );
    anyhow::ensure!(
        role != "embedding" || provider != "anthropic",
        "Anthropic does not provide embeddings; choose Ollama or another embedding provider"
    );
    let cfg = model_config_mut(config, role);
    let changed_provider = cfg.provider != provider;
    if changed_provider {
        cfg.api_key = None;
        cfg.base_url = None;
    }
    cfg.provider = provider.to_string();
    cfg.role = match role {
        "scoring" => LlmRole::Scoring,
        "embedding" => LlmRole::Embedding,
        _ => LlmRole::Drafting,
    };
    let default = if !changed_provider {
        cfg.model.as_str()
    } else {
        model_default(provider, role)
    };
    cfg.model = p.model_id(&format!("Choose the {role} model"), default)?;
    if provider == "ollama" {
        cfg.base_url = Some(
            p.ask(
                "Ollama endpoint",
                cfg.base_url
                    .as_deref()
                    .or(Some("http://localhost:11434/v1")),
            )?,
        );
        cfg.context_window = ask_u32(
            p,
            "Context window (tokens; larger contexts use more memory)",
            if changed_provider {
                16384
            } else {
                cfg.context_window
            },
        )?;
        cfg.timeout_seconds = 600;
        cfg.model = ollama::ensure_model(
            cfg.base_url.as_deref().expect("endpoint set above"),
            &cfg.model,
            cfg.context_window,
            role,
        )
        .await?;
        cfg.base_url = Some(format!(
            "{}/v1",
            ollama::native_endpoint(cfg.base_url.as_deref().expect("endpoint set above"))?
        ));
        cfg.api_key = None;
    } else if provider != "faux" {
        if provider == "openai-compatible" {
            cfg.base_url = Some(p.ask(
                "OpenAI-compatible /v1 API endpoint",
                cfg.base_url.as_deref(),
            )?);
            anyhow::ensure!(
                reqwest::Url::parse(cfg.base_url.as_deref().unwrap_or("")).is_ok(),
                "Provide a valid API endpoint URL"
            );
        }
        println!("The API key can also come from the provider's standard environment variable. Enter keeps any saved key.");
        let key = p.secret(&format!("{provider} API key"))?;
        if !key.is_empty() {
            cfg.api_key = Some(key);
        }
        cfg.context_window = ask_u32(
            p,
            "Model context capacity (use the model's actual supported value)",
            cfg.context_window,
        )?;
    }
    cfg.supports_embeddings = true;
    if role == "embedding" {
        cfg.max_tokens = 0;
    } else {
        cfg.max_tokens = cfg
            .max_tokens
            .max(256)
            .min(cfg.context_window.saturating_sub(128));
    }
    get_hired_llm::build_provider(cfg)?;
    Ok(())
}
async fn setup_models(config: &mut AppConfig, path: &Path, p: &mut dyn Prompter) -> Result<()> {
    const HOSTED: &[(&str, &str)] = &[
        ("openai", "OpenAI"),
        ("openrouter", "OpenRouter"),
        ("anthropic", "Anthropic"),
        ("gemini-native", "Google Gemini"),
        ("gemini", "Gemini (OpenAI-compatible)"),
        ("openai-compatible", "Custom OpenAI-compatible endpoint"),
    ];
    let default = match config.drafting_llm.provider.as_str() {
        "faux" => "3",
        "ollama" => "1",
        _ => "2",
    };
    let selection = p.choose(
        "Model setup",
        &[
            ("1", "Local Ollama · run a model on your computer"),
            ("2", "Hosted API · use your provider and API key"),
            ("3", "Offline demo · use sample data and simulated actions"),
        ],
        default,
    )?;
    let provider = match selection.to_ascii_lowercase().as_str() {
        "1" | "ollama" | "local" => "ollama".to_string(),
        "3" | "faux" | "offline" => "faux".into(),
        "2" | "api" => {
            let configured = &config.drafting_llm.provider;
            let current = HOSTED
                .iter()
                .find(|(value, _)| value == configured)
                .map_or("openai", |(value, _)| *value);
            let provider = p.choose("Hosted provider", HOSTED, current)?;
            provider.to_ascii_lowercase()
        }
        other => other.to_string(),
    };
    anyhow::ensure!(
        provider_supported(&provider),
        "Unsupported provider {provider}"
    );
    let mut next = config.clone();
    configure_model(&mut next, "drafting", &provider, p).await?;
    if ask_bool(p, "Use the same provider/model for scoring?", true)? {
        next.scoring_llm = next.drafting_llm.clone();
        next.scoring_llm.role = LlmRole::Scoring;
        next.scoring_llm.temperature = 0.3;
        next.scoring_llm.max_tokens = 1024.min(next.scoring_llm.context_window.saturating_sub(128));
        // Reuse the prepared context alias; no second multi-gigabyte download is necessary.
    } else {
        let mut choices = vec![("ollama", "Local Ollama"), ("faux", "Offline demo")];
        choices.extend_from_slice(HOSTED);
        let scoring_provider = p.choose("Scoring provider", &choices, &provider)?;
        configure_model(&mut next, "scoring", &scoring_provider, p).await?;
    }
    let embed_provider = if provider == "faux" {
        "faux".to_string()
    } else {
        let suggested = if matches!(provider.as_str(), "ollama" | "anthropic" | "openrouter") {
            "ollama"
        } else {
            provider.as_str()
        };
        let mut choices = vec![
            ("-", "Keep current"),
            ("ollama", "Local Ollama"),
            ("faux", "Offline demo"),
        ];
        choices.extend(
            HOSTED
                .iter()
                .copied()
                .filter(|(value, _)| *value != "anthropic"),
        );
        p.choose("Embedding provider", &choices, suggested)?
    };
    if embed_provider != "-" {
        configure_model(
            &mut next,
            "embedding",
            &embed_provider.to_ascii_lowercase(),
            p,
        )
        .await?;
    }
    persist(config, next, path, None)?;
    Ok(())
}

pub async fn choose_model(
    config: &mut AppConfig,
    path: &Path,
    role: Option<&str>,
    model: Option<&str>,
) -> Result<()> {
    let mut prompt = TerminalPrompt;
    let role = match role {
        Some(role) => role.to_string(),
        None if model.is_some() => "drafting".into(),
        None => prompt.choose(
            "Choose a model role",
            &[
                ("drafting", "Drafting and chat"),
                ("scoring", "Scoring"),
                ("embedding", "Embeddings"),
                ("both", "Drafting and scoring"),
                ("all", "All roles"),
            ],
            "drafting",
        )?,
    };
    let roles = role_names(&role)?;
    let mut next = config.clone();
    for role in roles {
        let current = model_config(&next, role);
        let chosen = match model {
            Some(model) => model.to_string(),
            None if crate::terminal_ui::is_interactive() => {
                let saved = format!("{} · current", current.model);
                let suggested = model_default(&current.provider, role);
                let mut choices = vec![("current", saved.as_str())];
                if !suggested.is_empty() && suggested != current.model {
                    choices.push(("default", suggested));
                }
                choices.push(("custom", "Enter a model ID"));
                match prompt
                    .choose(&format!("Choose {role} model"), &choices, "current")?
                    .as_str()
                {
                    "current" => current.model.clone(),
                    "default" => suggested.to_owned(),
                    _ => prompt.ask(&format!("{role} model ID"), None)?,
                }
            }
            None => prompt.ask(&format!("{role} model"), Some(&current.model))?,
        };
        let cfg = model_config_mut(&mut next, role);
        cfg.model = if cfg.provider == "ollama" {
            ollama::ensure_model(
                cfg.base_url
                    .as_deref()
                    .unwrap_or("http://localhost:11434/v1"),
                &chosen,
                cfg.context_window,
                role,
            )
            .await?
        } else {
            chosen
        };
    }
    persist(config, next, path, None)?;
    println!("Model selection saved. New chat requests use it; a running service reloads configuration automatically.");
    Ok(())
}

async fn setup_profile(config: &mut AppConfig, path: &Path, p: &mut dyn Prompter) -> Result<()> {
    let db = Database::new(&config.database_path).await?;
    let existing = ProfileRepo::load(db.pool()).await?;
    let (mut profile, keep) = loop {
        let mut choices = vec![
            ("1", "Enter profile manually"),
            ("2", "Import a resume or profile file"),
        ];
        if existing.is_some() {
            choices.push(("3", "Keep existing profile"));
        }
        choices.push(("4", "Skip for now"));
        let selection = p.choose(
            "Profile setup",
            &choices,
            if existing.is_some() { "3" } else { "1" },
        )?;
        match selection.as_str() {
            "4" | "skip" => return Ok(()),
            "3" | "keep" => {
                if let Some(profile) = existing.clone() {
                    break (profile, true);
                }
                eprintln!("No saved profile yet. Enter your details or import a file.");
            }
            "2" | "import" => {
                println!("PDF, DOCX, Markdown, and text imports send extracted text to {} ({}). JSON and TOML are read locally.",
                config.drafting_llm.provider, config.drafting_llm.model);
                println!("Press Enter on an empty path to go back.");
                let file = p.ask("File path", None)?;
                if file.is_empty() {
                    continue;
                }
                let imported = async {
                    let normalized = crate::profile::resume_path(&file)?;
                    let ext = normalized.extension().and_then(|ext| ext.to_str());
                    let provider = match ext.map(str::to_ascii_lowercase).as_deref() {
                        Some("md" | "txt" | "pdf" | "docx") => {
                            Some(crate::profile::build_resume_provider(&config.drafting_llm)?)
                        }
                        _ => None,
                    };
                    crate::profile::ingest_profile(&file, &db, provider.as_deref(), None).await
                }
                .await;
                match imported {
                    Ok(profile) => break (profile, false),
                    Err(error) => eprintln!("\nImport failed. {error:#}\n"),
                }
            }
            "1" | "guided" => {
                let mut profile = existing.clone().unwrap_or_else(|| UserProfile::new("", ""));
                profile.name = p.ask("Full name", Some(&profile.name))?;
                profile.email = p.ask("Contact email", Some(&profile.email))?;
                anyhow::ensure!(
                    !profile.name.trim().is_empty() && profile.email.contains('@'),
                    "Enter your real name and a valid contact email"
                );
                profile.headline = ask_optional(
                    p,
                    "Professional headline (optional)",
                    profile.headline.as_deref(),
                )?;
                profile.summary =
                    ask_optional(p, "Career summary (facts only)", profile.summary.as_deref())?;
                profile.location =
                    ask_optional(p, "Current location", profile.location.as_deref())?;
                profile.phone = ask_optional(p, "Phone (optional)", profile.phone.as_deref())?;
                profile.github = ask_optional(
                    p,
                    "GitHub username or URL (optional)",
                    profile.github.as_deref(),
                )?;
                profile.website = ask_optional(
                    p,
                    "Website/portfolio URL (optional)",
                    profile.website.as_deref(),
                )?;
                profile.linkedin =
                    ask_optional(p, "LinkedIn URL (optional)", profile.linkedin.as_deref())?;
                profile.twitter =
                    ask_optional(p, "X/Twitter URL (optional)", profile.twitter.as_deref())?;
                profile.skills = ask_list(
                    p,
                    "Skills you can demonstrate (comma-separated)",
                    &profile.skills,
                )?;
                if ask_bool(p, "Add or replace work experience entries?", false)? {
                    profile.experiences.clear();
                    while ask_bool(p, "Add a work experience?", profile.experiences.is_empty())? {
                        anyhow::ensure!(
                        profile.experiences.len() < 30,
                        "At most 30 guided experience entries; edit the exported profile for more"
                    );
                        let title = p.ask("Job title", None)?;
                        let company = p.ask("Company", None)?;
                        anyhow::ensure!(
                            !title.is_empty() && !company.is_empty(),
                            "Experience requires title and company"
                        );
                        profile.experiences.push(Experience {
                            title,
                            company,
                            start_date: ask_optional(p, "Start date YYYY-MM", None)?,
                            end_date: ask_optional(p, "End date YYYY-MM; '-' for current", None)?,
                            description: ask_optional(p, "Responsibilities and scope", None)?,
                            highlights: ask_list(
                                p,
                                "Verifiable achievements (comma-separated)",
                                &[],
                            )?,
                        });
                    }
                }
                if ask_bool(p, "Add or replace project entries?", false)? {
                    profile.projects.clear();
                    while ask_bool(p, "Add a project?", profile.projects.is_empty())? {
                        anyhow::ensure!(profile.projects.len() < 30, "At most 30 guided projects");
                        let name = p.ask("Project name", None)?;
                        anyhow::ensure!(!name.is_empty(), "Project requires a name");
                        profile.projects.push(Project {
                            name,
                            description: ask_optional(p, "What you personally built", None)?,
                            url: ask_optional(p, "Project URL", None)?,
                            repo: ask_optional(p, "Repository URL", None)?,
                            tech_stack: ask_list(p, "Technologies (comma-separated)", &[])?,
                            highlights: ask_list(p, "Verifiable results (comma-separated)", &[])?,
                        });
                    }
                }
                if ask_bool(p, "Add or replace education entries?", false)? {
                    profile.education.clear();
                    while ask_bool(p, "Add education?", profile.education.is_empty())? {
                        anyhow::ensure!(
                            profile.education.len() < 20,
                            "At most 20 guided education entries"
                        );
                        profile.education.push(Education {
                            institution: p.ask("Institution", None)?,
                            degree: p.ask("Degree or qualification", None)?,
                            field: p.ask("Field of study", None)?,
                            start_date: ask_optional(p, "Start date", None)?,
                            end_date: ask_optional(p, "End date", None)?,
                            gpa: ask_optional(p, "GPA (optional)", None)?,
                        });
                    }
                }
                profile.resume_path = ask_optional(
                    p,
                    "PDF/DOCX resume upload path (optional)",
                    profile.resume_path.as_deref(),
                )?;
                break (profile, false);
            }
            _ => eprintln!("Choose one of the displayed profile options."),
        }
    };
    if !keep || ask_bool(p, "Update career goals/preferences?", false)? {
        profile.preferences.roles = ask_list(
            p,
            "Target roles (comma-separated)",
            &profile.preferences.roles,
        )?;
        profile.preferences.locations = ask_list(
            p,
            "Target locations (comma-separated)",
            &profile.preferences.locations,
        )?;
        profile.preferences.remote_only =
            ask_bool(p, "Remote roles only?", profile.preferences.remote_only)?;
        profile.preferences.preferred_stages = ask_list(
            p,
            "Preferred company stages (comma-separated)",
            &profile.preferences.preferred_stages,
        )?;
        profile.preferences.interests = ask_list(
            p,
            "Industries/product interests (comma-separated)",
            &profile.preferences.interests,
        )?;
        profile.preferences.excluded_companies = ask_list(
            p,
            "Excluded companies (comma-separated)",
            &profile.preferences.excluded_companies,
        )?;
    }
    anyhow::ensure!(
        !profile.name.is_empty() && profile.email.contains('@'),
        "Profile needs a name and contact email"
    );
    if let Some(resume) = profile.resume_path.as_mut() {
        let canonical = std::fs::canonicalize(&*resume)
            .with_context(|| format!("Resume upload path does not exist: {resume}"))?;
        *resume = canonical.to_string_lossy().into_owned();
    }
    profile.build_evidence_bank();
    ProfileRepo::save_with_evidence(db.pool(), &profile).await?;
    let export = Path::new(&config.data_dir).join("profile.json");
    write_private(&export, &serde_json::to_string_pretty(&profile)?)?;
    let mut next = config.clone();
    next.profile_path = Some(
        std::fs::canonicalize(&export)?
            .to_string_lossy()
            .into_owned(),
    );
    persist(config, next, path, None)?;
    println!(
        "Profile saved to SQLite and {}. This canonical profile is kept for future edits.",
        export.display()
    );
    Ok(())
}

fn setup_sources(config: &mut AppConfig, path: &Path, p: &mut dyn Prompter) -> Result<()> {
    println!("Enter board or company slugs for ATS sources and full URLs for RSS feeds.");
    let mut next = config.clone();
    let sources = &mut next.sources;
    sources.yc_enabled = ask_bool(p, "YC company discovery?", sources.yc_enabled)?;
    sources.hn_enabled = ask_bool(p, "HN Who is hiring?", sources.hn_enabled)?;
    sources.remotive_enabled = ask_bool(
        p,
        "Remotive remote-job discovery (at most four fetches/day)?",
        sources.remotive_enabled,
    )?;
    sources.yc_batches = ask_list(
        p,
        "YC batches (optional comma-separated)",
        &sources.yc_batches,
    )?;
    sources.greenhouse_boards = ask_list(
        p,
        "Greenhouse boards (comma-separated)",
        &sources.greenhouse_boards,
    )?;
    sources.lever_companies = ask_list(
        p,
        "Lever companies (comma-separated)",
        &sources.lever_companies,
    )?;
    sources.ashby_boards = ask_list(p, "Ashby boards (comma-separated)", &sources.ashby_boards)?;
    sources.workable_accounts = ask_list(
        p,
        "Workable accounts (comma-separated)",
        &sources.workable_accounts,
    )?;
    sources.rss_feeds = ask_list(p, "RSS/Atom URLs (comma-separated)", &sources.rss_feeds)?;
    for url in &sources.rss_feeds {
        anyhow::ensure!(reqwest::Url::parse(url).is_ok(), "Invalid RSS URL: {url}");
    }
    sources.keywords = ask_list(
        p,
        "Discovery keywords (comma-separated; '-' for none)",
        &sources.keywords,
    )?;
    persist(config, next, path, None)
}
fn setup_schedule(config: &mut AppConfig, path: &Path, p: &mut dyn Prompter) -> Result<()> {
    println!("Use six cron fields in UTC, starting with seconds. For every six hours, enter 0 0 */6 * * *.");
    let mut next = config.clone();
    let schedule = &mut next.schedule;
    schedule.discover_cron = p.ask("Discover/prepare cron", Some(&schedule.discover_cron))?;
    schedule.track_cron = p.ask("Reply/follow-up check cron", Some(&schedule.track_cron))?;
    schedule.digest_cron = p.ask("Daily digest cron", Some(&schedule.digest_cron))?;
    schedule.max_per_source = number(
        &p.ask(
            "Maximum per source each run",
            Some(&schedule.max_per_source.to_string()),
        )?,
        "Maximum per source",
    )?;
    schedule.digest_limit = number(
        &p.ask("Digest items", Some(&schedule.digest_limit.to_string()))?,
        "Digest items",
    )?;
    persist(config, next, path, None)
}
fn setup_safety(config: &mut AppConfig, path: &Path, p: &mut dyn Prompter) -> Result<()> {
    println!("Every email and application requires approval. Dry run simulates delivery.");
    let mut next = config.clone();
    next.dry_run = ask_bool(p, "Keep dry-run enabled?", next.dry_run)?;
    next.safety.dry_run = next.dry_run;
    next.safety.daily_email_cap = ask_u32(p, "Daily email cap", next.safety.daily_email_cap)?;
    next.safety.daily_application_cap = ask_u32(
        p,
        "Daily application cap",
        next.safety.daily_application_cap,
    )?;
    next.safety.min_score_threshold = number(
        &p.ask(
            "Minimum opportunity score (0 to 1)",
            Some(&next.safety.min_score_threshold.to_string()),
        )?,
        "Minimum score",
    )?;
    next.safety.max_followups = ask_u32(
        p,
        "Maximum follow-ups per contact",
        next.safety.max_followups,
    )?;
    next.safety.followup_interval_days = ask_u32(
        p,
        "Days between follow-ups",
        next.safety.followup_interval_days,
    )?;
    next.auto_approve_sources.clear();
    next.safety.auto_submit = false;
    persist(config, next, path, None)
}
fn setup_monitoring(config: &mut AppConfig, path: &Path, p: &mut dyn Prompter) -> Result<()> {
    println!(
        "Private GitHub monitoring is opt-in. Private evidence can be included in model requests."
    );
    let mut next = config.clone();
    let monitoring = &mut next.monitoring;
    monitoring.github_enabled = ask_bool(p, "Monitor GitHub activity?", monitoring.github_enabled)?;
    if monitoring.github_enabled {
        monitoring.github_username = ask_optional(
            p,
            "GitHub username (or use profile GitHub)",
            monitoring.github_username.as_deref(),
        )?;
        monitoring.github_private_enabled = ask_bool(
            p,
            "Include authorized private repositories (requires GITHUB_TOKEN)?",
            monitoring.github_private_enabled,
        )?;
        monitoring.github_content_enabled = ask_bool(
            p,
            "Observe README, languages and repository files?",
            monitoring.github_content_enabled,
        )?;
        monitoring.github_history_enabled = ask_bool(
            p,
            "Backfill account-attributed commit history?",
            monitoring.github_history_enabled,
        )?;
        monitoring.github_repositories = ask_list(
            p,
            "Additional owner/repo repositories (comma-separated)",
            &monitoring.github_repositories,
        )?;
    }
    monitoring.resume_paths = ask_list(
        p,
        "Resume files to watch (comma-separated; '-' for none)",
        &monitoring.resume_paths,
    )?;
    for file in &mut monitoring.resume_paths {
        *file = std::fs::canonicalize(&*file)
            .with_context(|| format!("Watched resume does not exist: {file}"))?
            .to_string_lossy()
            .into_owned();
    }
    monitoring.interval_seconds = number(
        &p.ask(
            "GitHub poll interval in seconds (minimum effective 60)",
            Some(&monitoring.interval_seconds.to_string()),
        )?,
        "Poll interval",
    )?;
    monitoring.learning_enabled = ask_bool(
        p,
        "Learn bounded matching and writing preferences from choices?",
        monitoring.learning_enabled,
    )?;
    persist(config, next, path, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    struct Script(VecDeque<String>);
    impl Prompter for Script {
        fn ask(&mut self, _: &str, default: Option<&str>) -> Result<String> {
            let answer = self.0.pop_front().context("EOF scripted input")?;
            Ok(if answer.is_empty() {
                default.unwrap_or("").into()
            } else {
                answer
            })
        }
        fn secret(&mut self, label: &str) -> Result<String> {
            self.ask(label, None)
        }
    }
    fn temp_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "get-hired-settings-{}/config.toml",
            uuid::Uuid::new_v4()
        ))
    }
    #[tokio::test]
    async fn gmail_setup_keeps_new_client_disabled_until_oauth_without_exposing_credentials() {
        let path = temp_path();
        let mut cfg = AppConfig::default();
        cfg.gmail.refresh_token = Some("old-client-token".into());
        let mut input = Script(
            [
                "yes",
                "new-client",
                "hidden-secret",
                "ada@example.com",
                "no",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        );
        setup_with_prompt(&mut cfg, &path, Some("gmail"), &mut input)
            .await
            .unwrap();
        assert!(!cfg.gmail.enabled);
        assert!(cfg.gmail.refresh_token.is_none());
        assert_eq!(cfg.gmail.client_secret.as_deref(), Some("hidden-secret"));
        assert!(!show(&cfg, Some("gmail")).unwrap().contains("hidden-secret"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn typed_settings_preserve_unknown_secrets_and_reject_invalid_types_and_live_paths() {
        let path = temp_path();
        let mut cfg = AppConfig::default();
        cfg.scoring_llm.api_key = Some("existing-secret".into());
        cfg.save(path.to_str()).unwrap();
        let mut raw = std::fs::read_to_string(&path).unwrap();
        raw.push_str("\n[future_plugin]\nprivate_token = 'unknown-secret'\n");
        std::fs::write(&path, raw).unwrap();
        set(&mut cfg, &path, "safety.daily_email_cap", "3")
            .await
            .unwrap();
        assert_eq!(cfg.safety.daily_email_cap, 3);
        assert_eq!(cfg.scoring_llm.api_key.as_deref(), Some("existing-secret"));
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("unknown-secret"));
        assert!(saved.contains("existing-secret"));
        let before = saved;
        assert!(set(&mut cfg, &path, "safety.daily_email_cap", "\"oops\"")
            .await
            .is_err());
        assert!(set(&mut cfg, &path, "database_path", "different.db")
            .await
            .is_err());
        assert!(set(&mut cfg, &path, "safety.auto_submit", "true")
            .await
            .is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        set(&mut cfg, &path, "scoring_llm.api_key", "null")
            .await
            .unwrap();
        assert!(cfg.scoring_llm.api_key.is_none());
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("unknown-secret"));
        set(&mut cfg, &path, "dry_run", "false").await.unwrap();
        assert!(!cfg.safety.dry_run);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn redacts_secrets_in_selected_objects_and_individual_keys() {
        let mut cfg = AppConfig::default();
        cfg.telegram.bot_token = Some("123:super-secret-token".into());
        cfg.gmail.refresh_token = Some("gmail-secret".into());
        cfg.scoring_llm.api_key = Some("model-secret".into());
        assert!(!show(&cfg, None).unwrap().contains("super-secret-token"));
        assert!(!show(&cfg, Some("scoring_llm"))
            .unwrap()
            .contains("model-secret"));
        assert!(!show(&cfg, Some("gmail.refresh_token"))
            .unwrap()
            .contains("gmail-secret"));
        assert!(show(&cfg, Some("sources.keywords"))
            .unwrap()
            .starts_with('['));
        assert!(show(&cfg, Some("missing")).is_err());
    }
    #[test]
    fn output_and_context_token_settings_remain_visible_while_credentials_are_redacted() {
        let cfg = AppConfig::default();
        assert_eq!(
            serde_json::from_str::<Value>(&show(&cfg, Some("drafting_llm.max_tokens")).unwrap())
                .unwrap(),
            serde_json::json!(cfg.drafting_llm.max_tokens)
        );
        assert_eq!(
            serde_json::from_str::<Value>(
                &show(&cfg, Some("drafting_llm.context_window")).unwrap()
            )
            .unwrap(),
            serde_json::json!(cfg.drafting_llm.context_window)
        );
        let mut data = serde_json::json!({"ContextTokens":16384,"max_tokens":2048,"max_new_tokens":1024,"accessToken":"private","bot_token":"private","refresh_token":"private","api_key":"private"});
        redact(&mut data, "");
        assert_eq!(data["ContextTokens"], 16384);
        assert_eq!(data["max_tokens"], 2048);
        assert_eq!(data["max_new_tokens"], 1024);
        for key in ["accessToken", "bot_token", "refresh_token", "api_key"] {
            assert_eq!(data[key], "***redacted***");
        }
    }
    #[tokio::test]
    async fn eof_does_not_loop_or_overwrite_existing_config() {
        let path = temp_path();
        let mut cfg = AppConfig::default();
        cfg.save(path.to_str()).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();
        let result = setup_with_prompt(
            &mut cfg,
            &path,
            Some("safety"),
            &mut Script(VecDeque::new()),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    struct Guided;
    impl Prompter for Guided {
        fn ask(&mut self, label: &str, default: Option<&str>) -> Result<String> {
            Ok(match label {
                "Profile setup" => "1",
                "Full name" => "Ada Lovelace",
                "Contact email" => "ada@example.com",
                "Skills you can demonstrate (comma-separated)" => "Rust, Tokio",
                "Add or replace work experience entries?" | "Add or replace project entries?" => {
                    "yes"
                }
                "Job title" => "Backend Engineer",
                "Company" => "Acme",
                "Project name" => "Career harness",
                "What you personally built" => "Implemented source-backed job matching",
                "Target roles (comma-separated)" => "Backend Engineer",
                _ => default.unwrap_or(""),
            }
            .to_string())
        }
        fn secret(&mut self, _: &str) -> Result<String> {
            Ok(String::new())
        }
    }
    #[tokio::test]
    async fn guided_profile_saves_factual_entries_and_canonical_profile_path() {
        let path = temp_path();
        let mut cfg = AppConfig {
            data_dir: path
                .parent()
                .unwrap()
                .join("data")
                .to_string_lossy()
                .into_owned(),
            database_path: path
                .parent()
                .unwrap()
                .join("state.db")
                .to_string_lossy()
                .into_owned(),
            ..Default::default()
        };
        setup_with_prompt(&mut cfg, &path, Some("profile"), &mut Guided)
            .await
            .unwrap();
        let canonical = cfg.profile_path.as_ref().unwrap();
        assert!(Path::new(canonical).is_absolute());
        let exported: UserProfile =
            serde_json::from_str(&std::fs::read_to_string(canonical).unwrap()).unwrap();
        assert_eq!(exported.name, "Ada Lovelace");
        assert_eq!(exported.experiences.len(), 1);
        assert_eq!(exported.projects.len(), 1);
        assert_eq!(exported.preferences.roles, vec!["Backend Engineer"]);
        let db = Database::new(&cfg.database_path).await.unwrap();
        let saved = ProfileRepo::load(db.pool()).await.unwrap().unwrap();
        assert_eq!(saved.id, exported.id);
        assert_eq!(saved.skills, vec!["Rust", "Tokio"]);
        db.close().await;
        // Close the wizard's short-lived pool before removing its data directory on Windows.
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
