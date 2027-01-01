//! get-hired CLI configuration module.
//!
//! Supports layered configuration from:
//! 1. Default values
//! 2. Config file (`~/.config/get-hired/config.toml` or `--config <path>`)
//! 3. Environment variables (`GET_HIRED_*`)
//! 4. CLI arguments

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use get_hired_core::types::{SafetyLimits, ScoringRubric};
use get_hired_llm::config::{LlmConfig, LlmRole};
use get_hired_outreach::GmailOAuthConfig;
use get_hired_pipeline::ScheduleConfig;
use get_hired_plugin_api::McpServerSpec;

/// Top-level application configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub monitoring: crate::monitoring::MonitoringConfig,
    /// Database file path
    pub database_path: String,
    /// Log level (trace, debug, info, warn, error)
    pub log_level: String,
    /// Whether to run in dry-run mode (no real sending)
    pub dry_run: bool,
    /// LLM configuration for the scoring (cheap) model
    pub scoring_llm: LlmConfig,
    /// LLM configuration for the drafting (strong) model
    pub drafting_llm: LlmConfig,
    /// LLM configuration for embeddings
    pub embedding_llm: LlmConfig,
    /// Telegram bot configuration
    pub telegram: TelegramConfig,
    /// Gmail OAuth2 configuration
    pub gmail: GmailOAuthConfig,
    /// Sources opted into automatic approval without human click (when `!dry_run`)
    pub auto_approve_sources: Vec<String>,
    /// Enabled discovery sources and ATS boards
    pub sources: SourcesConfig,
    /// Cron schedule configuration
    pub schedule: ScheduleConfig,
    /// Safety limits
    pub safety: SafetyLimits,
    /// Scoring rubric
    pub scoring: ScoringRubric,
    /// Browser application auto-fill configuration
    pub apply: ApplyConfig,
    /// External MCP tool server configuration (`rmcp` client bridges)
    pub mcp: McpConfig,
    /// Profile file path (JSON/TOML/MD)
    pub profile_path: Option<String>,
    /// Data directory for storing artifacts
    pub data_dir: String,
}

/// Configuration for Model Context Protocol (MCP) tool integrations.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct McpConfig {
    /// Whether external MCP child-process servers are connected during pipeline runs
    pub enabled: bool,
    /// Configured external MCP stdio servers
    pub servers: Vec<McpServerSpec>,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            servers: Vec::new(),
        }
    }
}

/// Configuration for automated ATS application form-filling (Greenhouse, Lever, Ashby, Workable).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ApplyConfig {
    /// Whether the apply stage is enabled
    pub enabled: bool,
    /// Run Playwright headless Chromium (true) or headed (false)
    pub headless: bool,
    /// Path to the single-instance Node.js Playwright sidecar script
    pub sidecar_script: String,
    /// Optional explicit path to Chrome/Chromium executable
    pub chrome_path: Option<String>,
    /// Directory where pre-submit and CAPTCHA screenshots are stored
    pub screenshots_dir: String,
}

impl Default for ApplyConfig {
    fn default() -> Self {
        let detected_chrome = [
            "/usr/bin/google-chrome",
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
        ]
        .iter()
        .find(|p| std::path::Path::new(p).exists())
        .map(|p| (*p).to_string());
        Self {
            enabled: true,
            headless: true,
            sidecar_script: "sidecar/playwright/index.mjs".to_string(),
            chrome_path: detected_chrome,
            screenshots_dir: default_data_path("screenshots"),
        }
    }
}

/// Telegram bot configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TelegramConfig {
    /// Bot token from @BotFather
    pub bot_token: Option<String>,
    /// Your Telegram chat ID for receiving messages
    pub chat_id: Option<i64>,
    /// Whether Telegram integration is enabled
    pub enabled: bool,
}

/// Configured discovery sources (YC, HN, ATS boards, Funding RSS).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SourcesConfig {
    pub yc_enabled: bool,
    pub yc_batches: Vec<String>,
    pub hn_enabled: bool,
    pub remotive_enabled: bool,
    pub greenhouse_boards: Vec<String>,
    pub lever_companies: Vec<String>,
    pub ashby_boards: Vec<String>,
    pub workable_accounts: Vec<String>,
    pub rss_feeds: Vec<String>,
    pub keywords: Vec<String>,
}

impl Default for SourcesConfig {
    fn default() -> Self {
        Self {
            yc_enabled: true,
            yc_batches: vec![],
            hn_enabled: true,
            remotive_enabled: false,
            greenhouse_boards: vec![],
            lever_companies: vec![],
            ashby_boards: vec![],
            workable_accounts: vec![],
            rss_feeds: vec![],
            keywords: vec![],
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            monitoring: Default::default(),
            database_path: default_data_path("get-hired.db"),
            log_level: "info".to_string(),
            dry_run: true,
            scoring_llm: LlmConfig {
                provider: "openai".to_string(),
                api_key: None,
                base_url: None,
                model: "gpt-4o-mini".to_string(),
                max_tokens: 1024,
                temperature: 0.3,
                role: LlmRole::Scoring,
                ..LlmConfig::default()
            },
            drafting_llm: LlmConfig {
                provider: "openai".to_string(),
                api_key: None,
                base_url: None,
                model: "gpt-4o".to_string(),
                max_tokens: 2048,
                temperature: 0.7,
                role: LlmRole::Drafting,
                ..LlmConfig::default()
            },
            embedding_llm: LlmConfig {
                provider: "openai".to_string(),
                api_key: None,
                base_url: None,
                model: "text-embedding-3-small".to_string(),
                max_tokens: 0,
                temperature: 0.0,
                role: LlmRole::Embedding,
                ..LlmConfig::default()
            },
            telegram: TelegramConfig::default(),
            gmail: GmailOAuthConfig::default(),
            auto_approve_sources: vec![],
            sources: SourcesConfig::default(),
            schedule: ScheduleConfig::default(),
            safety: SafetyLimits::default(),
            scoring: ScoringRubric::default(),
            apply: ApplyConfig::default(),
            mcp: McpConfig::default(),
            profile_path: None,
            data_dir: default_data_dir(),
        }
    }
}

impl AppConfig {
    /// Use the same delivery policy for status displays and the approval gate.
    pub fn effective_dry_run(&self, faux: bool) -> bool {
        faux || self.dry_run || self.safety.dry_run || self.offline_demo()
    }

    pub fn offline_demo(&self) -> bool {
        [&self.drafting_llm, &self.scoring_llm, &self.embedding_llm]
            .iter()
            .all(|model| model.provider.eq_ignore_ascii_case("faux"))
    }

    /// Resolve the config file path (explicit CLI path or XDG default).
    pub fn resolve_config_path(config_path: Option<&str>) -> PathBuf {
        config_path
            .map(PathBuf::from)
            .unwrap_or_else(Self::config_path)
    }

    /// Load configuration from defaults, TOML file, and environment variables.
    pub fn load(config_path: Option<&str>) -> anyhow::Result<Self> {
        use figment::{
            providers::{Env, Format, Serialized, Toml},
            Figment,
        };

        let mut figment = Figment::from(Serialized::defaults(AppConfig::default()));

        let config_file = Self::resolve_config_path(config_path);
        if config_file.exists() {
            figment = figment.merge(Toml::file(&config_file));
        }

        // Environment variables override file values:
        // GET_HIRED__SCORING_LLM__API_KEY -> scoring_llm.api_key
        figment = figment.merge(Env::prefixed("GET_HIRED__").split("__"));

        let config: AppConfig = figment
            .extract()
            .map_err(|e| anyhow::anyhow!("Configuration error: {}", e))?;

        config.validate()?;
        Ok(config)
    }

    /// Reject invalid policy before a long-running service starts.
    pub fn validate(&self) -> anyhow::Result<()> {
        self.schedule.validate()?;
        anyhow::ensure!(
            (0.0..=1.0).contains(&self.safety.min_score_threshold),
            "safety.min_score_threshold must be between 0 and 1"
        );
        for weight in [
            self.scoring.skills_weight,
            self.scoring.stage_weight,
            self.scoring.role_weight,
            self.scoring.location_weight,
            self.scoring.interest_weight,
        ] {
            anyhow::ensure!(
                weight.is_finite() && weight >= 0.0,
                "scoring weights must be finite and nonnegative"
            );
        }
        anyhow::ensure!(
            self.monitoring.interval_seconds >= 1,
            "monitoring.interval_seconds must be positive"
        );
        anyhow::ensure!(
            self.schedule.max_per_source > 0 && self.schedule.digest_limit > 0,
            "schedule limits must be positive"
        );
        Ok(())
    }

    /// Save this configuration to disk as TOML, creating parent directories if needed.
    pub fn save(&self, config_path: Option<&str>) -> anyhow::Result<PathBuf> {
        let path = Self::resolve_config_path(config_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let content = toml::to_string_pretty(self)?;
        use std::io::Write;
        let temporary = path.with_extension(format!("toml.{}.tmp", uuid::Uuid::new_v4()));
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let result = (|| -> std::io::Result<()> {
            let mut file = options.open(&temporary)?;
            file.write_all(content.as_bytes())?;
            file.sync_all()?;
            std::fs::rename(&temporary, &path)?;
            #[cfg(unix)]
            std::fs::File::open(
                path.parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| std::path::Path::new(".")),
            )?
            .sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result?;
        Ok(path)
    }

    /// Apply explicit CLI overrides (such as `--dry-run`).
    pub fn apply_cli_overrides(&mut self, dry_run_flag: bool) {
        if dry_run_flag {
            self.dry_run = true;
            self.safety.dry_run = true;
        }
    }

    /// Generate a default TOML config string.
    pub fn generate_default_config() -> String {
        let config = AppConfig::default();
        toml::to_string_pretty(&config).unwrap_or_else(|_| "# Error generating config".to_string())
    }

    /// Get the default config file path (`~/.config/get-hired/config.toml`).
    pub fn config_path() -> PathBuf {
        let mut p = dirs_config_path();
        p.push("config.toml");
        p
    }
}

/// Mask a sensitive token or API key for safe display.
pub fn mask_secret(secret: Option<&str>) -> String {
    match secret {
        Some(s) if !s.trim().is_empty() => {
            let len = s.chars().count();
            if len <= 8 {
                "***set***".to_string()
            } else {
                let prefix: String = s.chars().take(4).collect();
                let suffix: String = s.chars().skip(len - 4).collect();
                format!("{}...{}", prefix, suffix)
            }
        }
        _ => "(not set)".to_string(),
    }
}

fn dirs_config_path() -> PathBuf {
    dirs_config_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn dirs_config_dir() -> Option<PathBuf> {
    std::env::var("XDG_CONFIG_HOME")
        .map(|p| PathBuf::from(p).join("get-hired"))
        .ok()
        .or_else(|| {
            std::env::var("HOME")
                .map(|h| PathBuf::from(h).join(".config").join("get-hired"))
                .ok()
        })
}

fn default_data_dir() -> String {
    std::env::var("XDG_DATA_HOME")
        .map(|p| format!("{}/get-hired", p))
        .unwrap_or_else(|_| {
            std::env::var("HOME")
                .map(|h| format!("{}/.local/share/get-hired", h))
                .unwrap_or_else(|_| "./data".to_string())
        })
}

fn default_data_path(filename: &str) -> String {
    format!("{}/{}", default_data_dir(), filename)
}

#[cfg(test)]
mod tests {
    #[test]
    fn live_delivery_requires_both_dry_run_flags_off() {
        let mut config = super::AppConfig {
            dry_run: false,
            ..Default::default()
        };
        assert!(config.effective_dry_run(false));
        config.safety.dry_run = false;
        assert!(!config.effective_dry_run(false));
        assert!(config.effective_dry_run(true));
        config.apply_cli_overrides(true);
        assert!(config.effective_dry_run(false));
    }

    use super::*;

    #[test]
    fn test_config_save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("get_hired_cfg_test_{}", uuid::Uuid::new_v4()));
        let cfg_path = dir.join("config.toml");
        let cfg_str = cfg_path.to_str().unwrap();

        let mut cfg = AppConfig::default();
        cfg.scoring_llm.provider = "openrouter".to_string();
        cfg.scoring_llm.api_key = Some("sk-or-v1-secret1234".to_string());
        cfg.telegram.enabled = true;
        cfg.telegram.bot_token = Some("123456:ABC-DEF".to_string());
        cfg.gmail.sender_email = Some("ada@example.com".to_string());
        cfg.sources.greenhouse_boards = vec!["stripe".to_string()];
        cfg.apply.headless = false;
        cfg.apply.sidecar_script = "sidecar/playwright/index.mjs".to_string();
        cfg.mcp.servers.push(McpServerSpec {
            name: "fetch".to_string(),
            command: "npx".to_string(),
            args: vec![
                "-y".to_string(),
                "@modelcontextprotocol/server-fetch".to_string(),
            ],
            ..Default::default()
        });
        cfg.save(Some(cfg_str)).unwrap();

        let loaded = AppConfig::load(Some(cfg_str)).unwrap();
        assert_eq!(loaded.scoring_llm.provider, "openrouter");
        assert_eq!(
            loaded.scoring_llm.api_key.as_deref(),
            Some("sk-or-v1-secret1234")
        );
        assert!(loaded.telegram.enabled);
        assert_eq!(
            loaded.gmail.sender_email.as_deref(),
            Some("ada@example.com")
        );
        assert_eq!(loaded.sources.greenhouse_boards, vec!["stripe".to_string()]);
        assert!(!loaded.apply.headless);
        assert_eq!(loaded.apply.sidecar_script, "sidecar/playwright/index.mjs");
        assert_eq!(loaded.mcp.servers.len(), 1);
        assert_eq!(loaded.mcp.servers[0].name, "fetch");
        assert_eq!(
            mask_secret(loaded.scoring_llm.api_key.as_deref()),
            "sk-o...1234"
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
