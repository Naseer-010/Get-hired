# get-hired

An agentic, Rust-native job search and startup outreach harness built around a durable SQLite pipeline, type-safe human approval gates, an evidence-grounded claim bank, and Telegram/TUI/CLI control.

> **Status:** All 5 roadmap goals complete. 10 Rust workspace crates, 61 tests, frozen plugin API, MCP integration, interactive chat REPL, and a 7-tab TUI dashboard. `dry_run = true` by default for safety.

---

## Table of Contents

1. [Overview](#overview)
2. [Quick Start](#quick-start)
3. [Installation](#installation)
4. [Configuration](#configuration)
5. [CLI Reference](#cli-reference)
6. [Interactive Chat Mode](#interactive-chat-mode)
7. [LLM Providers](#llm-providers)
8. [Telegram Setup](#telegram-setup)
9. [Gmail OAuth2 Setup](#gmail-oauth2-setup)
10. [Discovery Sources](#discovery-sources)
11. [Automated Applications](#automated-applications)
12. [Plugins & MCP](#plugins--mcp)
13. [Folder Structure](#folder-structure)
14. [Contributing](#contributing)
15. [Roadmap & License](#roadmap--license)

---

## Overview

`get-hired` is an **agentic job search pipeline** that automates the tedious parts of job hunting while keeping you in full control. It discovers opportunities from multiple sources, researches companies, drafts personalized outreach grounded in your evidence bank, fills ATS application forms, and routes everything through human approval gates before any action is taken.

### Key Features

- **Multi-source discovery** — YC Directory, HN "Who is hiring", Greenhouse, Lever, Ashby, Workable boards, and RSS feeds
- **Evidence-grounded outreach** — Drafts cite your actual achievements, not hallucinated claims
- **Type-safe approval gates** — `Approved<T>` tokens enforced at compile time; nothing sends without your explicit OK
- **Automated ATS form-filling** — Greenhouse, Lever, Ashby with Playwright; CAPTCHA detection (never bypasses)
- **Interactive chat REPL** — `get-hired chat` for LLM-powered career coaching with `/` commands
- **Telegram bot control** — Approve/skip/edit from your phone with screenshot cards
- **7-tab TUI dashboard** — Full pipeline visibility with keyboard shortcuts
- **Plugin API & MCP** — Frozen `v0.1.0` API; connect external MCP tools or expose get-hired as an MCP server
- **Safety first** — `dry_run = true` by default, daily email/application caps, no-repeat-contact checks

### Architecture

```text
               ┌────────────── Telegram / CLI / TUI / Chat (Channel trait) ─────┐
               │ digests · approve/edit/skip · screenshots · captcha pause      │
               └────────────────▲──────────────────────────────┬────────────────┘
                                │ events                       │ commands
┌────────────┐   ┌──────────────┴──────────────────────────────▼────────────────┐
│ Sources    │──▶│ Pipeline (durable state machine, SQLite)                      │
│ (plugins)  │   │ Discover → Dedupe → Score → Research → Draft / Fill Form →   │
└────────────┘   │ [Approval gate] → Send / Submit → Track → Follow-up          │
                 └──────┬───────────────────┬──────────────────┬────────────────┘
                        │                   │                  │
                  LLM providers      Browser sidecar &    Evidence & Answer
                  (trait + faux)    MCP Tools (rmcp 3.12)   Banks (SQLite)
```

---

## Quick Start

Get up and running in 5 minutes with the offline faux mode (no API keys needed):

```bash
# 1. Clone and build
git clone https://github.com/youruser/get-hired.git
cd get-hired
cargo build --bin get-hired

# 2. Initialize workspace
cargo run --bin get-hired -- init

# 3. Create your profile
cargo run --bin get-hired -- profile template -o profile.json
# Edit profile.json with your details...
cargo run --bin get-hired -- profile ingest profile.json --faux --no-embed

# 4. Run the full pipeline in safe offline mode
cargo run --bin get-hired -- run --faux --send-digest

# 5. Explore the interactive chat
cargo run --bin get-hired -- chat --faux

# 6. Launch the TUI dashboard
cargo run --bin get-hired -- tui --faux
```

> **Note:** The `--faux` flag uses `FauxProvider`, `FauxSource`, `MockBrowserDriver`, and `MockEmailSender` — no real API calls, no real emails, no real browser. Perfect for exploring the tool safely.

---

## Installation

### Prerequisites

| Requirement | Version | Notes |
|---|---|---|
| **Rust** | 1.88+ | Install via [rustup.rs](https://rustup.rs) |
| **Node.js** | 20+ | Only for live ATS form-filling (Playwright sidecar) |
| **Chrome/Chromium** | Any | Only for live ATS form-filling; auto-detected |
| **SQLite** | Embedded | Bundled via `sqlx`; no system install needed |

### Optional Performance Tools

```bash
# Faster linking (recommended for development)
sudo apt install mold
# Build caching
cargo install sccache
```

### Build from Source

```bash
# Full build
cargo build --bin get-hired --release

# Verify
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Install Playwright sidecar (only for live ATS applications)
cd sidecar/playwright && npm install && cd ../..
```

---

## Configuration

`get-hired` uses a layered configuration system (powered by `figment`):

1. **Defaults** — Sensible defaults built into the binary
2. **Config file** — `~/.config/get-hired/config.toml` (or `--config <path>`)
3. **Environment variables** — `GET_HIRED__SECTION__KEY` (double underscore separator)
4. **CLI flags** — `--dry-run`, `--faux`, etc.

### Getting Started with Configuration

```bash
# Generate a default config file
get-hired config generate -o ~/.config/get-hired/config.toml

# Or copy the annotated example
cp config.example.toml ~/.config/get-hired/config.toml

# View current resolved config
get-hired config show

# View config file path
get-hired config path
```

### Key Environment Variables

| Variable | Description |
|---|---|
| `GET_HIRED_CONFIG` | Path to config file |
| `OPENAI_API_KEY` | OpenAI API key (fallback) |
| `OPENROUTER_API_KEY` | OpenRouter API key (fallback) |
| `ANTHROPIC_API_KEY` | Anthropic API key (fallback) |
| `GEMINI_API_KEY` | Gemini API key (fallback) |
| `GET_HIRED__SCORING_LLM__API_KEY` | Scoring model API key |
| `GET_HIRED__DRAFTING_LLM__API_KEY` | Drafting model API key |
| `GET_HIRED__TELEGRAM__BOT_TOKEN` | Telegram bot token |

### Safety Settings

```toml
[safety]
daily_email_cap = 15        # Max emails per day
daily_application_cap = 10  # Max applications per day
min_score_threshold = 0.7   # Minimum score to proceed (0.0–1.0)
max_followups = 2           # Max follow-up emails per contact
followup_interval_days = 5  # Days between follow-ups
dry_run = true              # KEEP TRUE until ready for live
auto_submit = false         # Require human approval for all actions
```

> See [`config.example.toml`](config.example.toml) for the complete annotated reference.

---

## CLI Reference

### Global Flags

| Flag | Description |
|---|---|
| `-c, --config <PATH>` | Path to config file |
| `-l, --log-level <LEVEL>` | Log level: `trace`, `debug`, `info`, `warn`, `error` |
| `--dry-run` | Force dry-run mode |

### Commands

| Command | Description |
|---|---|
| `init [path]` | Initialize workspace (config, DB, sample profile) |
| `profile ingest <file>` | Ingest profile from JSON/TOML/MD/TXT |
| `profile show` | Show current profile |
| `profile template [-o file]` | Generate sample profile JSON |
| `profile evidence [-q query]` | Search evidence bank |
| `sources list` | List configured sources |
| `sources add <kind> <value>` | Add a source (greenhouse, lever, yc-batch, etc.) |
| `sources remove <kind> <value>` | Remove a source |
| `sources toggle <source> <bool>` | Enable/disable yc or hn |
| `sources test <source>` | Preview live fetch without saving |
| `run [--stages csv] [--faux]` | Run pipeline once |
| `serve [--foreground] [--faux]` | Start scheduler + Telegram bot |
| `chat [--faux]` | **Interactive chat REPL** with `/` commands |
| `tui [--faux]` | Launch 7-tab TUI dashboard |
| `drafts list [--status s]` | List drafts by status |
| `drafts show <id>` | Show draft details |
| `drafts approve <id> [--faux]` | Approve and send a draft |
| `drafts edit <id> <body>` | Edit draft body |
| `drafts skip <id>` | Skip a draft |
| `apply list [--status s]` | List applications |
| `apply show <id>` | Show application details + screenshot |
| `apply approve <id> [--faux]` | Approve and submit |
| `apply complete <id>` | Mark CAPTCHA-paused app as done |
| `apply skip <id>` | Skip an application |
| `answers add <pattern> <answer>` | Save reusable Q&A |
| `answers list` | List answer bank entries |
| `answers match <question>` | Test answer matching |
| `llm set-key <provider> <key>` | Configure LLM provider |
| `llm test [--faux]` | Test LLM connectivity |
| `llm show` | Show LLM config (keys masked) |
| `gmail setup` | Configure Gmail OAuth2 |
| `gmail auth` | Run OAuth2 authorization flow |
| `gmail test` | Verify Gmail API connection |
| `telegram setup <token>` | Configure Telegram bot |
| `telegram test [--send-sample]` | Test bot connection |
| `telegram digest [--preview]` | Send/preview daily digest |
| `mcp add <name> <cmd>` | Register external MCP server |
| `mcp list` | List MCP servers |
| `mcp test [name]` | Test MCP connection |
| `mcp serve` | Expose as read-only MCP server |
| `plugins` | Show plugin API info & manifests |
| `config show` | Show resolved configuration |
| `config generate [-o file]` | Generate default config |
| `config set-dry-run <bool>` | Toggle dry-run mode |
| `export [what] [--format f]` | Export data (json/csv) |
| `audit [--limit n] [--kind k]` | Show audit log |
| `status` | Show pipeline status |

---

## Interactive Chat Mode

Launch with `get-hired chat` for an interactive REPL where you can converse with the LLM and use `/` slash commands:

```bash
get-hired chat           # Uses configured LLM provider
get-hired chat --faux    # Uses offline FauxProvider
```

### Slash Commands

| Command | Description |
|---|---|
| `/help` | Show all available commands |
| `/profile` | View current profile |
| `/profile setup` | Interactive profile creation wizard |
| `/resume <path>` | Upload and parse a resume (JSON/TOML supported) |
| `/github <username>` | Link your GitHub profile |
| `/projects list` | List saved projects |
| `/projects add` | Add a project interactively |
| `/sources` | Show configured discovery sources |
| `/llm` | Show LLM provider config |
| `/config` | Show configuration summary |
| `/status` | Show pipeline statistics |
| `/drafts [status]` | List drafts |
| `/apply [status]` | List applications |
| `/evidence <query>` | Search evidence bank |
| `/clear` | Clear chat history |
| `/quit` | Exit |

### Free-Text Prompting

Anything that doesn't start with `/` is sent to the configured LLM as a prompt. The LLM has your profile context and can help with:

- "Draft a cold email to Stripe's engineering team"
- "What skills should I highlight for backend roles?"
- "Help me prepare for an interview at Figma"
- "Review this cover letter and suggest improvements"

---

## LLM Providers

`get-hired` uses three LLM roles (each can use a different provider/model):

| Role | Purpose | Default Model |
|---|---|---|
| **Scoring** | Opportunity scoring (cheap, fast) | `gpt-4o-mini` |
| **Drafting** | Message drafting, dossier research (strong) | `gpt-4o` |
| **Embedding** | Evidence bank embeddings | `text-embedding-3-small` |

### Supported Providers

| Provider | Config Value | Notes |
|---|---|---|
| OpenAI | `openai` | Default; direct API |
| OpenRouter | `openrouter` | Multi-model gateway |
| Anthropic | `anthropic` | Claude models (complete only, no embed) |
| Gemini | `gemini` | Via OpenAI-compatible endpoint |
| Ollama | `ollama` | Local models; set `base_url` |
| FauxProvider | `faux` | Offline deterministic (for testing) |

### Setup

```bash
# Option 1: CLI command
get-hired llm set-key openrouter sk-or-v1-... --role scoring --model openai/gpt-4o-mini
get-hired llm set-key anthropic sk-ant-... --role drafting --model claude-sonnet-4-20250514

# Option 2: Environment variables
export OPENAI_API_KEY=sk-...
export ANTHROPIC_API_KEY=sk-ant-...

# Option 3: config.toml
# [scoring_llm]
# provider = "openrouter"
# api_key = "sk-or-v1-..."
# model = "openai/gpt-4o-mini"

# Verify
get-hired llm test
```

---

## Telegram Setup

### 1. Create a Bot

1. Open Telegram and message [@BotFather](https://t.me/BotFather)
2. Send `/newbot` and follow the prompts
3. Copy the bot token (e.g., `123456789:ABCdefGHIjklMNOpqrsTUVwxyz`)

### 2. Get Your Chat ID

1. Message your new bot (send any message)
2. Visit `https://api.telegram.org/bot<TOKEN>/getUpdates`
3. Find `"chat":{"id": 123456789}` in the response

### 3. Configure

```bash
get-hired telegram setup 123456789:ABCdefGHIjklMNOpqrsTUVwxyz --chat-id 123456789
get-hired telegram test --send-sample
```

### Bot Commands

| Command | Description |
|---|---|
| `/status` | Show pipeline status |
| `/digest` | Send daily digest now |
| `/run` | Trigger a pipeline run |
| `/pause` | Pause all pipeline activity |
| `/resume` | Resume pipeline |
| `/cancel` | Cancel pending operations |
| `/help` | Show help |

The bot also sends **approval cards** with inline buttons (`Approve & Send`, `Edit`, `Skip`) for drafts and applications, including pre-submit screenshots for ATS forms.

---

## Gmail OAuth2 Setup

### 1. Create Google Cloud Credentials

1. Go to [Google Cloud Console](https://console.cloud.google.com)
2. Create a project (or select existing)
3. Enable the **Gmail API**
4. Go to **Credentials** → **Create Credentials** → **OAuth client ID**
5. Select **Desktop app**
6. Download the client ID and secret

### 2. Configure and Authorize

```bash
# Save credentials
get-hired gmail setup \
  --client-id YOUR_CLIENT_ID.apps.googleusercontent.com \
  --client-secret GOCSPX-your-secret \
  --sender-email you@gmail.com

# Run OAuth2 authorization (opens browser for consent)
get-hired gmail auth

# Verify connection
get-hired gmail test
```

### Features

- **RFC 5322 MIME sending** with Base64URL encoding
- **Thread-based follow-ups** using Gmail thread IDs
- **Inbound reply detection** that auto-cancels scheduled follow-ups
- **Daily sending cap** (default: 15/day)
- **No-repeat cold contact** enforcement

---

## Discovery Sources

| Source | Type | Config Key | Example |
|---|---|---|---|
| YC Directory | Built-in | `yc_batches` | `get-hired sources add yc-batch W25` |
| HN "Who is hiring" | Built-in | `hn_enabled` | `get-hired sources toggle hn true` |
| Greenhouse | ATS board | `greenhouse_boards` | `get-hired sources add greenhouse stripe` |
| Lever | ATS board | `lever_companies` | `get-hired sources add lever databricks` |
| Ashby | ATS board | `ashby_boards` | `get-hired sources add ashby ramp` |
| Workable | ATS board | `workable_accounts` | `get-hired sources add workable notion` |
| RSS/Atom | Feed URL | `rss_feeds` | `get-hired sources add rss https://...` |
| FauxSource | Testing | — | `get-hired run --faux` |

```bash
# Preview without saving to DB
get-hired sources test yc --limit 5
get-hired sources test greenhouse --filter "rust backend"

# List all configured sources
get-hired sources list
```

---

## Automated Applications

### How ATS Form-Filling Works

1. **Detection** — Pipeline identifies Greenhouse/Lever/Ashby application URLs
2. **Field Resolution** — Maps profile fields → form fields, checks Answer Bank, asks LLM for custom questions
3. **Form Filling** — Playwright sidecar fills the form (headless Chrome)
4. **Screenshot** — Takes pre-submit screenshot for review
5. **Approval** — Sends screenshot to Telegram with Approve/Skip buttons
6. **Submit** — Only after human approval (or auto-submit if configured)

### Answer Bank

Pre-seed answers for sensitive or recurring questions:

```bash
get-hired answers add "work authorization" "Yes, authorized to work" --sensitive
get-hired answers add "sponsorship" "No visa sponsorship required" --sensitive
get-hired answers add "salary expectation" "Competitive market rate"
get-hired answers list
get-hired answers match "Do you require visa sponsorship?"
```

### CAPTCHA Handling

> **get-hired never attempts to solve or bypass CAPTCHAs.** If a CAPTCHA is detected, the sidecar saves a screenshot, pauses the application, and sends a Telegram alert with the URL for you to complete manually. Use `get-hired apply complete <id>` after finishing.

---

## Plugins & MCP

### Plugin API (`v0.1.0`)

The `get-hired-plugin-api` crate freezes the public extension contracts:

| Trait | Purpose |
|---|---|
| `Source` | Discover opportunities |
| `Tool` | Provide read-only research tools |
| `Hook` | React to pipeline events |
| `Channel` | Send/receive messages (approval flow) |

```bash
# View plugin API version and registered manifests
get-hired plugins
```

### Creating a Plugin

1. Add `get-hired-plugin-api` as a dependency
2. Implement one of the traits (`Source`, `Tool`, `Hook`, `Channel`)
3. Register your plugin in the `PluginRegistry`

```rust
use get_hired_plugin_api::{Source, SourceContext, Opportunity};

pub struct MySource;

#[async_trait]
impl Source for MySource {
    fn name(&self) -> &str { "my-source" }
    async fn discover(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        // Your discovery logic here
        Ok(vec![])
    }
}
```

### MCP (Model Context Protocol)

Connect external tools or expose get-hired as an MCP server:

```bash
# Connect an external MCP server
get-hired mcp add fetch npx --arg -y --arg @modelcontextprotocol/server-fetch
get-hired mcp test fetch

# List connected servers
get-hired mcp list

# Expose get-hired as a read-only MCP server
# (for Claude Desktop, Cursor, Antigravity, etc.)
get-hired mcp serve

# Remove a server
get-hired mcp remove fetch
```

**Read-only MCP tools exposed by `get-hired mcp serve`:**

| Tool | Description |
|---|---|
| `get_status` | Pipeline status and statistics |
| `list_opportunities` | List discovered opportunities |
| `search_evidence` | Search evidence bank |
| `list_drafts` | List outreach drafts |
| `list_applications` | List ATS applications |
| `list_answer_bank` | List answer bank entries |

---

## Folder Structure

```
get-hired/
├── Cargo.toml                 # Workspace manifest (10 crates)
├── Cargo.lock
├── README.md
├── CONTRIBUTING.md            # Developer guide
├── config.example.toml        # Annotated config reference
├── .gitignore
│
├── sidecar/playwright/
│   ├── index.mjs              # Node.js Playwright Chromium bridge
│   └── package.json           # npm dependencies
│
└── crates/
    ├── core/                  # Domain types & extension traits
    │   └── src/
    │       ├── types.rs       # Opportunity, Draft, Application, Contact, etc.
    │       ├── traits.rs      # Source, Tool, Hook, Channel traits
    │       ├── approval.rs    # ApprovalGate & Approved<T> (compile-time safety)
    │       ├── evidence.rs    # Evidence & EvidenceBank (keyword + cosine search)
    │       ├── profile.rs     # UserProfile, Experience, Project, Education
    │       ├── events.rs      # PipelineEvent & EventKind
    │       └── error.rs       # CoreError (thiserror)
    │
    ├── llm/                   # LLM provider abstraction
    │   └── src/
    │       ├── provider.rs    # LlmProvider trait, ChatMessage, CompletionRequest
    │       ├── openai.rs      # OpenAI-compatible (OpenAI, OpenRouter, Gemini, Ollama)
    │       ├── anthropic.rs   # Anthropic Claude adapter
    │       ├── faux.rs        # Deterministic FauxProvider (offline testing)
    │       ├── factory.rs     # build_provider() factory
    │       └── config.rs      # LlmConfig, LlmRole
    │
    ├── store/                 # SQLite persistence
    │   ├── migrations/
    │   │   ├── 001_initial.sql         # Core schema (10 tables)
    │   │   └── 002_outreach_tracking.sql  # Tracking extensions (4 tables)
    │   └── src/
    │       ├── db.rs          # Database connection (WAL mode)
    │       ├── models.rs      # Row types for sqlx
    │       └── repos/         # 14 typed repositories
    │           ├── opportunity_repo.rs
    │           ├── draft_repo.rs
    │           ├── application_repo.rs
    │           ├── evidence_repo.rs
    │           ├── profile_repo.rs
    │           ├── contact_repo.rs
    │           ├── dossier_repo.rs
    │           ├── sent_message_repo.rs
    │           ├── followup_repo.rs
    │           ├── answer_bank_repo.rs
    │           ├── pipeline_state_repo.rs
    │           ├── audit_repo.rs
    │           └── stats_repo.rs
    │
    ├── sources/               # Discovery sources
    │   └── src/
    │       ├── yc.rs          # YC Directory (yc-oss JSON API)
    │       ├── hn.rs          # HN Algolia ("Who is hiring")
    │       ├── ats.rs         # Greenhouse, Lever, Ashby, Workable
    │       ├── rss.rs         # RSS/Atom feeds (feed-rs)
    │       └── faux.rs        # FauxSource (offline testing)
    │
    ├── outreach/              # Scoring, research, drafting, email
    │   └── src/
    │       ├── scorer.rs      # OpportunityScorer (prompt-injection hardened)
    │       ├── dossier.rs     # DossierResearcher (HTTP + read-only MCP tools)
    │       ├── drafter.rs     # MessageDrafter (2-pass evidence-verified)
    │       ├── followup.rs    # FollowupGenerator
    │       ├── gmail.rs       # GmailClient (OAuth2) & MockEmailSender
    │       └── hooks.rs       # SelectionCoachHook & HookRegistry
    │
    ├── apply/                 # ATS form-filling
    │   └── src/
    │       ├── adapters.rs    # Greenhouse, Lever, Ashby adapters
    │       ├── browser.rs     # PlaywrightSidecar & MockBrowserDriver
    │       ├── questions.rs   # Field resolver & sensitive question detector
    │       └── submitter.rs   # submit_application(driver, Approved<SubmitRequest>)
    │
    ├── channels/              # Communication channels
    │   └── src/
    │       ├── telegram.rs    # TelegramChannel (teloxide, approval cards)
    │       ├── approval_card.rs  # HTML card formatters
    │       ├── digest.rs      # Daily digest formatter
    │       └── mock.rs        # MockChannel (testing)
    │
    ├── pipeline/              # Durable state machine
    │   └── src/
    │       ├── engine.rs      # Pipeline (Discover→Dedupe→Score→...→Digest)
    │       ├── scheduler.rs   # tokio-cron-scheduler jobs
    │       └── mcp_backend.rs # DatabaseMcpBackend
    │
    ├── plugin-api/            # Frozen extension API
    │   └── src/
    │       ├── lib.rs         # Public API surface (v0.1.0)
    │       ├── registry.rs    # PluginRegistry, ToolSafety, PluginManifest
    │       └── mcp.rs         # McpClientManager, McpToolAdapter, GetHiredMcpServer
    │
    └── cli/                   # Binary & user interface
        └── src/
            ├── main.rs        # CLI entry point & command routing
            ├── lib.rs         # clap command definitions
            ├── config.rs      # AppConfig (figment layered TOML/env)
            ├── chat.rs        # Interactive chat REPL (/commands + LLM)
            ├── tui.rs         # 7-tab ratatui TUI dashboard
            ├── profile.rs     # Profile ingestion helpers
            └── runtime.rs     # Pipeline/registry wiring
```

---

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for the full guide, including:

- Development environment setup
- Architecture overview with crate dependency graph
- How to add new sources, hooks, channels, and ATS adapters
- Code style guidelines
- Testing with mock/faux providers
- Pull request process

### Quick Development Checklist

```bash
# Build
cargo build --workspace

# Lint (must pass with zero warnings)
cargo clippy --workspace --all-targets -- -D warnings

# Format
cargo fmt --all

# Test
cargo test --workspace

# Validate Playwright sidecar
node -c sidecar/playwright/index.mjs
```

---

## Roadmap & License

### Completed Goals

- [x] **Goal 1:** Workspace skeleton, LLM providers, SQLite schema, profile & evidence ingestion, CLI/TUI foundation
- [x] **Goal 2:** Multi-source discovery, scoring, dossier research, Telegram digest, cron scheduler
- [x] **Goal 3:** Evidence-verified drafting, approval gates, Gmail OAuth2, follow-up tracking
- [x] **Goal 4:** ATS form-filling (Greenhouse, Lever, Ashby), answer bank, CAPTCHA handoff
- [x] **Goal 5:** Plugin API freeze (`v0.1.0`), MCP client/server integration

### Recent Additions

- Interactive chat REPL (`get-hired chat`) with `/` slash commands
- 6 bug fixes from codebase audit
- Comprehensive documentation (README, CONTRIBUTING.md, config.example.toml)

### License

MIT
