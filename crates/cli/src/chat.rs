//! Interactive chat REPL for get-hired.
//!
//! Provides an `opencode`-style interactive prompt where users can:
//! - Type free-text prompts to converse with the configured LLM
//! - Use `/` slash commands for configuration, profile management, and pipeline control
//! - Upload resumes, link GitHub profiles, and manage projects interactively

use anyhow::{Context, Result};
use std::sync::Arc;

use get_hired_core::profile::UserProfile;
use get_hired_core::types::{ApplicationStatus, DraftStatus};
use get_hired_llm::build_provider;
use get_hired_llm::faux::FauxProvider;
use get_hired_llm::provider::{ChatMessage, CompletionRequest, LlmProvider};
use get_hired_store::repos::{
    ApplicationRepo, DraftRepo, EvidenceRepo, OpportunityRepo, ProfileRepo,
};
use get_hired_store::Database;

use crate::config::AppConfig;

const BANNER: &str = r#"
  ┌─────────────────────────────────────────────────┐
  │         get-hired interactive chat               │
  │  Type a message to chat with the LLM             │
  │  Type /help for available commands               │
  │  Type /quit to exit                              │
  └─────────────────────────────────────────────────┘
"#;

const HELP_TEXT: &str = r#"
Available Commands:
─────────────────────────────────────────────────
  /help                  Show this help message
  /profile               View current profile summary
  /profile setup         Interactive profile creation wizard
  /resume <path>         Upload and parse a resume file (JSON/TOML/MD/TXT)
  /github <username>     Link your GitHub profile
  /projects list         List saved projects
  /projects add          Add a project interactively
  /sources               List configured discovery sources
  /llm                   Show LLM provider configuration
  /config                Show current configuration summary
  /status                Show pipeline status and statistics
  /run [--faux]          Execute the pipeline once
  /drafts [status]       List drafts (pending, sent, skipped, etc.)
  /apply [status]        List applications
  /evidence <query>      Search evidence bank
  /export <what>         Export data (opportunities, drafts, etc.)
  /clear                 Clear chat history
  /quit or /exit         Exit chat mode
─────────────────────────────────────────────────
  Anything else is sent to the LLM as a prompt.
"#;

/// Chat session state.
struct ChatSession {
    db: Database,
    config: AppConfig,
    provider: Arc<dyn LlmProvider>,
    history: Vec<ChatMessage>,
    profile: Option<UserProfile>,
}

impl ChatSession {
    async fn new(config: AppConfig, faux: bool) -> Result<Self> {
        let db = Database::new(&config.database_path).await?;

        let provider: Arc<dyn LlmProvider> = if faux {
            Arc::new(FauxProvider::default())
        } else if config.drafting_llm.api_key.is_some() {
            build_provider(&config.drafting_llm)?
        } else if config.scoring_llm.api_key.is_some() {
            build_provider(&config.scoring_llm)?
        } else {
            eprintln!("⚠  No LLM API key configured. Using FauxProvider (offline mode).");
            eprintln!("   Run /llm or `get-hired llm set-key` to configure a provider.\n");
            Arc::new(FauxProvider::default())
        };

        let profile = ProfileRepo::load(db.pool()).await.ok().flatten();

        let system_prompt = build_system_prompt(&profile);
        let history = vec![ChatMessage::system(system_prompt)];

        Ok(Self {
            db,
            config,
            provider,
            history,
            profile,
        })
    }

    /// Process a single input line.
    async fn process_input(&mut self, input: &str) -> Result<LoopAction> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Ok(LoopAction::Continue);
        }

        if trimmed.starts_with('/') {
            return self.handle_command(trimmed).await;
        }

        // Free-text prompt → send to LLM
        self.chat(trimmed).await?;
        Ok(LoopAction::Continue)
    }

    /// Handle a `/` slash command.
    async fn handle_command(&mut self, input: &str) -> Result<LoopAction> {
        let parts: Vec<&str> = input.splitn(3, ' ').collect();
        let cmd = parts[0].to_lowercase();
        let arg1 = parts.get(1).map(|s| s.trim());
        let arg2 = parts.get(2).map(|s| s.trim());

        match cmd.as_str() {
            "/help" | "/h" => {
                println!("{}", HELP_TEXT);
            }
            "/quit" | "/exit" | "/q" => {
                println!("Goodbye! 👋");
                return Ok(LoopAction::Quit);
            }
            "/clear" => {
                let system_prompt = build_system_prompt(&self.profile);
                self.history = vec![ChatMessage::system(system_prompt)];
                println!("Chat history cleared.");
            }
            "/profile" => {
                self.cmd_profile(arg1).await?;
            }
            "/resume" => {
                self.cmd_resume(arg1).await?;
            }
            "/github" => {
                self.cmd_github(arg1).await?;
            }
            "/projects" => {
                self.cmd_projects(arg1, arg2).await?;
            }
            "/sources" => {
                self.cmd_sources()?;
            }
            "/llm" => {
                self.cmd_llm_info()?;
            }
            "/config" => {
                self.cmd_config_info()?;
            }
            "/status" => {
                self.cmd_status().await?;
            }
            "/run" => {
                self.cmd_run(arg1)?;
            }
            "/drafts" => {
                self.cmd_drafts(arg1).await?;
            }
            "/apply" => {
                self.cmd_apply(arg1).await?;
            }
            "/evidence" => {
                self.cmd_evidence(arg1).await?;
            }
            "/export" => {
                self.cmd_export(arg1)?;
            }
            other => {
                println!("Unknown command: {}", other);
                println!("Type /help for available commands.");
            }
        }

        Ok(LoopAction::Continue)
    }

    // ── Slash command handlers ──────────────────────────────────────

    async fn cmd_profile(&mut self, sub: Option<&str>) -> Result<()> {
        match sub {
            Some("setup") => {
                self.interactive_profile_setup().await?;
            }
            _ => {
                if let Some(ref p) = self.profile {
                    println!("\n📋 Profile: {}", p.name);
                    println!("   Email: {}", p.email);
                    if let Some(ref loc) = p.location {
                        println!("   Location: {}", loc);
                    }
                    if let Some(ref gh) = p.github {
                        println!("   GitHub: {}", gh);
                    }
                    if let Some(ref li) = p.linkedin {
                        println!("   LinkedIn: {}", li);
                    }
                    if let Some(ref h) = p.headline {
                        println!("   Headline: {}", h);
                    }
                    if !p.skills.is_empty() {
                        println!(
                            "   Skills: {}",
                            p.skills
                                .iter()
                                .take(15)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                    println!("   Experiences: {}", p.experiences.len());
                    println!("   Projects: {}", p.projects.len());
                    println!("   Education: {}", p.education.len());
                    let all_ev = EvidenceRepo::all(self.db.pool()).await.unwrap_or_default();
                    println!("   Evidence bank: {} entries", all_ev.len());
                } else {
                    println!(
                        "No profile set up yet. Run /profile setup to create one."
                    );
                }
            }
        }
        Ok(())
    }

    async fn interactive_profile_setup(&mut self) -> Result<()> {
        println!("\n🧑 Interactive Profile Setup\n");

        let name = prompt_line("Full name: ")?;
        let email = prompt_line("Email: ")?;
        let location = prompt_line_opt("Location (or press Enter to skip): ")?;
        let headline = prompt_line_opt(
            "Headline (e.g. 'Backend Engineer | Rust & Go') (or Enter to skip): ",
        )?;
        let github = prompt_line_opt("GitHub username (or Enter to skip): ")?;
        let linkedin = prompt_line_opt("LinkedIn URL (or Enter to skip): ")?;

        println!("\nEnter skills (comma-separated, e.g. 'Rust, Go, PostgreSQL'):");
        let skills_raw = prompt_line("Skills: ")?;
        let skills: Vec<String> = skills_raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let mut profile = UserProfile::new(name, email);
        profile.location = location;
        profile.headline = headline;
        profile.github = github.map(|g| {
            if g.starts_with("http") {
                g
            } else {
                format!("https://github.com/{}", g)
            }
        });
        profile.linkedin = linkedin;
        profile.skills = skills;

        profile.build_evidence_bank();

        // Save to DB
        ProfileRepo::save(self.db.pool(), &profile).await?;
        EvidenceRepo::replace_bank(self.db.pool(), &profile.evidence_bank).await?;

        let ev_count = profile.evidence_bank.entries.len();
        self.profile = Some(profile);

        // Rebuild system prompt with new profile
        let system_prompt = build_system_prompt(&self.profile);
        if let Some(msg) = self.history.first_mut() {
            msg.content = system_prompt;
        }

        println!(
            "\n✅ Profile saved! ({} evidence entries) Use /profile to view it.",
            ev_count
        );
        Ok(())
    }

    async fn cmd_resume(&mut self, path: Option<&str>) -> Result<()> {
        let path = match path {
            Some(p) => p,
            None => {
                println!("Usage: /resume <path-to-resume>");
                println!("Supported formats: .json, .toml, .md, .txt");
                return Ok(());
            }
        };

        if !std::path::Path::new(path).exists() {
            println!("File not found: {}", path);
            return Ok(());
        }

        println!("📄 Parsing resume from: {}", path);

        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");

        match ext {
            "json" => {
                let content = std::fs::read_to_string(path)?;
                let mut profile: UserProfile =
                    serde_json::from_str(&content).context("Failed to parse JSON profile")?;
                profile.resume_path = Some(path.to_string());
                profile.build_evidence_bank();

                ProfileRepo::save(self.db.pool(), &profile).await?;
                EvidenceRepo::replace_bank(self.db.pool(), &profile.evidence_bank).await?;

                let count = profile.evidence_bank.entries.len();
                println!("✅ Profile loaded from JSON ({} evidence entries)", count);
                self.profile = Some(profile);
                let system_prompt = build_system_prompt(&self.profile);
                if let Some(msg) = self.history.first_mut() {
                    msg.content = system_prompt;
                }
            }
            "toml" => {
                let content = std::fs::read_to_string(path)?;
                let mut profile: UserProfile =
                    toml::from_str(&content).context("Failed to parse TOML profile")?;
                profile.resume_path = Some(path.to_string());
                profile.build_evidence_bank();

                ProfileRepo::save(self.db.pool(), &profile).await?;
                EvidenceRepo::replace_bank(self.db.pool(), &profile.evidence_bank).await?;

                let count = profile.evidence_bank.entries.len();
                println!("✅ Profile loaded from TOML ({} evidence entries)", count);
                self.profile = Some(profile);
                let system_prompt = build_system_prompt(&self.profile);
                if let Some(msg) = self.history.first_mut() {
                    msg.content = system_prompt;
                }
            }
            _ => {
                // For MD, TXT, PDF — save the path and suggest using the CLI ingest command
                if let Some(ref mut p) = self.profile {
                    p.resume_path = Some(path.to_string());
                    ProfileRepo::save(self.db.pool(), p).await?;
                    println!("📎 Resume path saved: {}", path);
                }
                println!("   For full parsing with LLM extraction, run:");
                println!("   get-hired profile ingest {}", path);
            }
        }

        Ok(())
    }

    async fn cmd_github(&mut self, username: Option<&str>) -> Result<()> {
        let username = match username {
            Some(u) => u,
            None => {
                println!("Usage: /github <username>");
                return Ok(());
            }
        };

        let url = if username.starts_with("http") {
            username.to_string()
        } else {
            format!("https://github.com/{}", username)
        };

        if let Some(ref mut p) = self.profile {
            p.github = Some(url.clone());
            ProfileRepo::save(self.db.pool(), p).await?;
            println!("✅ GitHub profile linked: {}", url);
        } else {
            println!("No profile exists yet. Run /profile setup first.");
        }

        Ok(())
    }

    async fn cmd_projects(&mut self, sub: Option<&str>, _extra: Option<&str>) -> Result<()> {
        match sub {
            Some("list") | None => {
                if let Some(ref p) = self.profile {
                    if p.projects.is_empty() {
                        println!("No projects saved. Use /projects add to add one.");
                    } else {
                        println!("\n📦 Projects ({}):\n", p.projects.len());
                        for proj in &p.projects {
                            println!("  • {} ", proj.name);
                            if let Some(ref desc) = proj.description {
                                println!("    {}", desc);
                            }
                            if !proj.tech_stack.is_empty() {
                                println!("    Tech: {}", proj.tech_stack.join(", "));
                            }
                            if let Some(ref url) = proj.url {
                                println!("    URL: {}", url);
                            }
                        }
                    }
                } else {
                    println!("No profile exists yet. Run /profile setup first.");
                }
            }
            Some("add") => {
                self.interactive_add_project().await?;
            }
            Some(other) => {
                println!("Unknown subcommand: /projects {}", other);
                println!("Available: /projects list, /projects add");
            }
        }
        Ok(())
    }

    async fn interactive_add_project(&mut self) -> Result<()> {
        if self.profile.is_none() {
            println!("No profile exists yet. Run /profile setup first.");
            return Ok(());
        }

        println!("\n📦 Add a New Project\n");
        let name = prompt_line("Project name: ")?;
        let description = prompt_line_opt("Description (or Enter to skip): ")?;
        let url = prompt_line_opt("URL (or Enter to skip): ")?;
        let repo = prompt_line_opt("Repository URL (or Enter to skip): ")?;
        let tech_raw = prompt_line("Tech stack (comma-separated): ")?;
        let tech_stack: Vec<String> = tech_raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        println!("Enter highlights (one per line, empty line to finish):");
        let mut highlights = Vec::new();
        loop {
            let hl = prompt_line("  > ")?;
            if hl.is_empty() {
                break;
            }
            highlights.push(hl);
        }

        let project = get_hired_core::profile::Project {
            name,
            description,
            url,
            repo,
            tech_stack,
            highlights,
        };

        let p = self.profile.as_mut().unwrap();
        p.projects.push(project);
        p.build_evidence_bank();

        ProfileRepo::save(self.db.pool(), p).await?;
        EvidenceRepo::replace_bank(self.db.pool(), &p.evidence_bank).await?;

        println!(
            "✅ Project added! Evidence bank updated ({} entries)",
            p.evidence_bank.entries.len()
        );
        Ok(())
    }

    fn cmd_sources(&self) -> Result<()> {
        let s = &self.config.sources;
        println!("\n🔍 Configured Sources:\n");
        println!(
            "  YC Directory: {} (batches: {:?})",
            if s.yc_enabled { "✅" } else { "❌" },
            s.yc_batches
        );
        println!(
            "  HN 'Who is hiring': {}",
            if s.hn_enabled { "✅" } else { "❌" }
        );
        if !s.greenhouse_boards.is_empty() {
            println!("  Greenhouse: {:?}", s.greenhouse_boards);
        }
        if !s.lever_companies.is_empty() {
            println!("  Lever: {:?}", s.lever_companies);
        }
        if !s.ashby_boards.is_empty() {
            println!("  Ashby: {:?}", s.ashby_boards);
        }
        if !s.workable_accounts.is_empty() {
            println!("  Workable: {:?}", s.workable_accounts);
        }
        if !s.rss_feeds.is_empty() {
            println!("  RSS feeds: {:?}", s.rss_feeds);
        }
        if !s.keywords.is_empty() {
            println!("  Keywords: {:?}", s.keywords);
        }
        println!("\n  Use `get-hired sources add <kind> <value>` to add sources.");
        Ok(())
    }

    fn cmd_llm_info(&self) -> Result<()> {
        let mask = crate::config::mask_secret;
        println!("\n🤖 LLM Configuration:\n");
        println!(
            "  Scoring:   {} / {} (key: {})",
            self.config.scoring_llm.provider,
            self.config.scoring_llm.model,
            mask(self.config.scoring_llm.api_key.as_deref()),
        );
        println!(
            "  Drafting:  {} / {} (key: {})",
            self.config.drafting_llm.provider,
            self.config.drafting_llm.model,
            mask(self.config.drafting_llm.api_key.as_deref()),
        );
        println!(
            "  Embedding: {} / {} (key: {})",
            self.config.embedding_llm.provider,
            self.config.embedding_llm.model,
            mask(self.config.embedding_llm.api_key.as_deref()),
        );
        Ok(())
    }

    fn cmd_config_info(&self) -> Result<()> {
        println!("\n⚙️  Configuration Summary:\n");
        println!("  Database: {}", self.config.database_path);
        println!("  Dry run: {}", self.config.dry_run);
        println!(
            "  Telegram: {}",
            if self.config.telegram.enabled {
                "✅ enabled"
            } else {
                "❌ disabled"
            }
        );
        println!(
            "  Gmail: {}",
            if self.config.gmail.enabled {
                "✅ enabled"
            } else {
                "❌ disabled"
            }
        );
        println!(
            "  Apply: {}",
            if self.config.apply.enabled {
                "✅ enabled"
            } else {
                "❌ disabled"
            }
        );
        println!(
            "  MCP: {}",
            if self.config.mcp.enabled {
                "✅ enabled"
            } else {
                "❌ disabled"
            }
        );
        println!(
            "  Safety: daily_email_cap={}, daily_app_cap={}, min_score={:.2}",
            self.config.safety.daily_email_cap,
            self.config.safety.daily_application_cap,
            self.config.safety.min_score_threshold,
        );
        println!("\n  Config path: {}", AppConfig::config_path().display());
        Ok(())
    }

    async fn cmd_status(&self) -> Result<()> {
        let opp_count = OpportunityRepo::count_total(self.db.pool())
            .await
            .unwrap_or(0);
        let pending_drafts = DraftRepo::by_status(self.db.pool(), DraftStatus::PendingApproval, 1000)
            .await
            .map(|v| v.len())
            .unwrap_or(0);
        let pending_apps =
            ApplicationRepo::by_status(self.db.pool(), ApplicationStatus::PendingApproval, 1000)
                .await
                .map(|v| v.len())
                .unwrap_or(0);
        let all_ev = EvidenceRepo::all(self.db.pool()).await.unwrap_or_default();

        println!("\n📊 Pipeline Status:\n");
        println!("  Opportunities: {}", opp_count);
        println!("  Pending drafts: {}", pending_drafts);
        println!("  Pending applications: {}", pending_apps);
        println!("  Evidence entries: {}", all_ev.len());
        println!(
            "  Mode: {}",
            if self.config.dry_run {
                "🧪 dry-run (safe)"
            } else {
                "🔴 LIVE"
            }
        );
        Ok(())
    }

    fn cmd_run(&self, arg: Option<&str>) -> Result<()> {
        let faux_flag = arg.map(|a| a.contains("faux")).unwrap_or(false);
        let mode = if faux_flag { " --faux" } else { "" };
        println!("💡 To run the pipeline, use the CLI:");
        println!("   get-hired run{} --send-digest", mode);
        println!("   (The pipeline runs outside chat mode for safety)");
        Ok(())
    }

    async fn cmd_drafts(&self, status: Option<&str>) -> Result<()> {
        let status_filter = status.unwrap_or("pending_approval");
        let draft_status = match status_filter {
            "pending" | "pending_approval" => DraftStatus::PendingApproval,
            "sent" => DraftStatus::Sent,
            "skipped" => DraftStatus::Skipped,
            "approved" => DraftStatus::Approved,
            "edited" => DraftStatus::Edited,
            "generated" => DraftStatus::Generated,
            _ => {
                println!(
                    "Unknown status '{}'. Valid: pending_approval, approved, sent, edited, skipped, generated",
                    status_filter
                );
                return Ok(());
            }
        };

        let drafts = DraftRepo::by_status(self.db.pool(), draft_status, 20).await?;

        if drafts.is_empty() {
            println!("No drafts with status '{}'.", status_filter);
        } else {
            println!("\n📝 Drafts ({} — {}):\n", status_filter, drafts.len());
            for d in &drafts {
                println!(
                    "  {} | {:16} | {} | {}",
                    &d.id.to_string()[..8],
                    d.status.as_str(),
                    d.channel,
                    d.subject.as_deref().unwrap_or("(DM)")
                );
            }
            println!("\n  Use `get-hired drafts approve <id>` to approve.");
        }
        Ok(())
    }

    async fn cmd_apply(&self, status: Option<&str>) -> Result<()> {
        let status_filter = status.unwrap_or("pending_approval");
        let app_status = match status_filter {
            "pending" | "pending_approval" => ApplicationStatus::PendingApproval,
            "submitted" => ApplicationStatus::Submitted,
            "filling" => ApplicationStatus::Filling,
            "approved" => ApplicationStatus::Approved,
            "failed" => ApplicationStatus::Failed,
            "skipped" => ApplicationStatus::Skipped,
            _ => {
                println!(
                    "Unknown status '{}'. Valid: pending_approval, filling, approved, submitted, failed, skipped",
                    status_filter
                );
                return Ok(());
            }
        };

        let apps = ApplicationRepo::by_status(self.db.pool(), app_status, 20).await?;

        if apps.is_empty() {
            println!("No applications with status '{}'.", status_filter);
        } else {
            println!(
                "\n📋 Applications ({} — {}):\n",
                status_filter,
                apps.len()
            );
            for a in &apps {
                println!(
                    "  {} | {:16} | {}",
                    &a.id.to_string()[..8],
                    a.status.as_str(),
                    a.platform,
                );
            }
        }
        Ok(())
    }

    async fn cmd_evidence(&self, query: Option<&str>) -> Result<()> {
        let query = match query {
            Some(q) => q,
            None => {
                println!("Usage: /evidence <search-query>");
                return Ok(());
            }
        };

        let entries = EvidenceRepo::search(self.db.pool(), query).await?;
        if entries.is_empty() {
            println!("No evidence entries matching '{}'.", query);
        } else {
            println!(
                "\n🔎 Evidence matching '{}' ({} results):\n",
                query,
                entries.len()
            );
            for e in entries.iter().take(15) {
                println!("  • [{}] {}", e.category, e.claim);
                if let Some(ref d) = e.details {
                    let short = if d.chars().count() > 80 {
                        format!("{}...", d.chars().take(77).collect::<String>())
                    } else {
                        d.clone()
                    };
                    println!("    {}", short);
                }
            }
        }
        Ok(())
    }

    fn cmd_export(&self, what: Option<&str>) -> Result<()> {
        let what = what.unwrap_or("all");
        println!("💡 To export data, use the CLI:");
        println!("   get-hired export {} --format json", what);
        println!("   get-hired export {} --format csv -o output.csv", what);
        Ok(())
    }

    // ── Free-text LLM chat ────────────────────────────────────────

    async fn chat(&mut self, user_msg: &str) -> Result<()> {
        self.history.push(ChatMessage::user(user_msg));

        let request = CompletionRequest::new(self.history.clone())
            .with_max_tokens(2048)
            .with_temperature(0.7);

        print!("\n🤖 ");
        match self.provider.complete(request).await {
            Ok(response) => {
                println!("{}\n", response.content);
                self.history
                    .push(ChatMessage::assistant(&response.content));

                // Keep history manageable (last 40 messages + system prompt)
                if self.history.len() > 42 {
                    let system = self.history.remove(0);
                    self.history.drain(..self.history.len() - 40);
                    self.history.insert(0, system);
                }
            }
            Err(e) => {
                eprintln!("Error from LLM: {}\n", e);
                // Remove the failed user message from history
                self.history.pop();
            }
        }

        Ok(())
    }
}

/// Build a system prompt that includes the user's profile context.
fn build_system_prompt(profile: &Option<UserProfile>) -> String {
    let mut prompt = String::from(
        "You are an expert career coach and job search assistant integrated into the \
         'get-hired' CLI tool. You help users craft compelling outreach messages, \
         prepare for interviews, analyze job opportunities, and optimize their job search strategy.\n\n\
         You have access to the user's profile and evidence bank for grounded, specific advice.\n\n",
    );

    if let Some(ref p) = profile {
        prompt.push_str("## User Profile\n");
        prompt.push_str(&format!("- Name: {}\n", p.name));
        prompt.push_str(&format!("- Email: {}\n", p.email));
        if let Some(ref loc) = p.location {
            prompt.push_str(&format!("- Location: {}\n", loc));
        }
        if let Some(ref h) = p.headline {
            prompt.push_str(&format!("- Headline: {}\n", h));
        }
        if !p.skills.is_empty() {
            prompt.push_str(&format!("- Skills: {}\n", p.skills.join(", ")));
        }
        if !p.experiences.is_empty() {
            prompt.push_str("\n### Experience\n");
            for exp in &p.experiences {
                prompt.push_str(&format!("- {} at {}", exp.title, exp.company));
                if let Some(ref start) = exp.start_date {
                    prompt.push_str(&format!(" ({}", start));
                    if let Some(ref end) = exp.end_date {
                        prompt.push_str(&format!(" – {})", end));
                    } else {
                        prompt.push_str(" – present)");
                    }
                }
                prompt.push('\n');
                for hl in &exp.highlights {
                    prompt.push_str(&format!("  • {}\n", hl));
                }
            }
        }
        if !p.projects.is_empty() {
            prompt.push_str("\n### Projects\n");
            for proj in &p.projects {
                prompt.push_str(&format!("- {}", proj.name));
                if !proj.tech_stack.is_empty() {
                    prompt.push_str(&format!(" ({})", proj.tech_stack.join(", ")));
                }
                prompt.push('\n');
                if let Some(ref desc) = proj.description {
                    prompt.push_str(&format!("  {}\n", desc));
                }
            }
        }
    } else {
        prompt.push_str(
            "No user profile is loaded yet. Recommend the user run `/profile setup` \
             or `/resume <path>` to get started.\n",
        );
    }

    prompt.push_str("\n## Guidelines\n");
    prompt.push_str("- Be concise and actionable\n");
    prompt.push_str("- When drafting messages, keep them under 500 characters\n");
    prompt.push_str("- Reference specific skills and experiences from the user's profile\n");
    prompt.push_str(
        "- For pipeline operations, suggest CLI commands rather than trying to execute them\n",
    );

    prompt
}

/// Loop control signal.
enum LoopAction {
    Continue,
    Quit,
}

/// Prompt for a single line of input (blocking).
fn prompt_line(prompt: &str) -> Result<String> {
    use std::io::Write;
    print!("{}", prompt);
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

/// Prompt for an optional line — returns None if empty.
fn prompt_line_opt(prompt: &str) -> Result<Option<String>> {
    let val = prompt_line(prompt)?;
    if val.is_empty() {
        Ok(None)
    } else {
        Ok(Some(val))
    }
}

/// Entry point for the interactive chat REPL.
pub async fn run_chat(config: AppConfig, faux: bool) -> Result<()> {
    println!("{}", BANNER);

    let mut session = ChatSession::new(config, faux).await?;

    // Show quick status on start
    if let Some(ref p) = session.profile {
        println!("  Welcome back, {}!\n", p.name);
    } else {
        println!("  No profile loaded. Start with /profile setup or /resume <path>\n");
    }

    loop {
        let input = match prompt_line("you → ") {
            Ok(s) => s,
            Err(_) => break, // EOF / Ctrl+D
        };

        match session.process_input(&input).await {
            Ok(LoopAction::Quit) => break,
            Ok(LoopAction::Continue) => {}
            Err(e) => {
                eprintln!("Error: {:#}", e);
            }
        }
    }

    Ok(())
}
