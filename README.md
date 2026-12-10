# get-hired

An open-source, self-hostable Rust harness for an always-on career agent. Configure your profile, goals, sources, and model once; the agent is intended to keep finding relevant work, understanding your evolving experience, and preparing applications and outreach for your approval.

> **Status:** Early implementation with a working scheduled job-search pipeline, 10 Rust workspace crates, SQLite persistence, model adapters, and approval interfaces. Opt-in public GitHub/resume monitoring and bounded company preference learning are implemented; richer project understanding and outcome-based learning remain roadmap work. Read [Current Capabilities and Gaps](#current-capabilities-and-gaps) before live use. `dry_run = true` by default.

---

## Table of Contents

1. [Overview](#overview) — vision, autonomy, and current implementation
2. [Quick Start](#quick-start)
3. [Installation](#installation)
4. [Configuration](#configuration)
5. [CLI Reference](#cli-reference)
6. [Interactive Chat Mode](#interactive-chat-mode)
7. [LLM Providers](#llm-providers) — API, cloud, local, remote, and minimum capabilities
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

`get-hired` is being built as an **always-on career agent that the user owns and configures**. After initial setup, it should proactively work toward the user's career goals without requiring a new instruction for every search, company investigation, or draft. The Rust harness owns scheduling, state, integrations, and approval rules; a replaceable model supplies language understanding and generation.

### Intended Always-On Workflow

1. **Keep understanding the user.** Monitor user-authorized GitHub contributions, new project repositories, project changes, and updated resumes. Turn supported changes into dated, source-linked profile evidence rather than inventing achievements.
2. **Learn from choices.** Use explicit preferences, approved or rejected opportunities, draft edits, and outcomes to improve future matching and suggestions. Learning here means updating the user's stored profile, evidence, and preferences; it does not require training or fine-tuning model weights.
3. **Find matching work proactively.** Search configured job sources on a schedule, deduplicate listings, and rank opportunities against the latest profile, interests, location, and constraints.
4. **Offer useful suggestions.** Surface relevant roles, skill gaps, projects to highlight, and ways to improve an application when new evidence or opportunities make them useful.
5. **Research people and companies.** Identify relevant founders, hiring managers, and engineering leads, with source-backed contact details and a concrete reason to reach out.
6. **Prepare applications and outreach.** Fill supported job forms and draft personalized cold emails or DMs grounded in the user's actual work.
7. **Ask before acting externally.** Present the recipient, message or application, and supporting evidence for approval before sending or submitting. Continue tracking replies and preparing follow-ups within the user's policy.

This is the product direction. The table below describes what the code supports today.

### Current Capabilities and Gaps

| Area | Implemented today | Still needed for the full vision |
|---|---|---|
| Background operation | `serve` runs scheduled pipeline work plus opt-in profile polling on startup and at configured intervals | Event-driven refresh and reliable unattended recovery across all integrations |
| Profile and resume | Manual ingestion and automatic content-change refresh of configured JSON/TOML/Markdown/text resume files | PDF/DOCX parsing and richer profile change history |
| GitHub | Poll public repositories and recent contribution events; persist deduplicated, dated source evidence | Private activity, repository-content analysis, and complete contribution history |
| Learning | Persist approve/skip/edit signals; bounded company-level matching adjustments with inspect/reset controls | Cross-company role/skill learning, draft-style learning, and outcome-based matching |
| Suggestions | Rule-based selection tips on pipeline events, digests, and prompted chat advice | Suggestions triggered by new GitHub/resume evidence and learned user interests |
| Job discovery | YC companies, HN hiring posts, Greenhouse, Lever, Ashby, Workable, and RSS | Broader sources, stronger cross-source deduplication, and fresh-listing detection |
| People and outreach | Company-page research, model-generated contact hints, draft generation, Gmail sending, and reply/follow-up tracking | Verified contact provenance and actual LinkedIn/Twitter DM delivery |
| Applications | Greenhouse/Lever/Ashby adapters, screenshots, answer bank, approval and CAPTCHA handoff | Reliable per-application browser sessions, restart recovery, required-field checks, and confirmed submission receipts |
| Model choice | Separate scoring, drafting, and embedding configurations; built-in adapters and custom OpenAI-compatible endpoints | Capability checks, context budgeting, and adapters for additional native API protocols |

**Live-use limitations:** Non-email drafts have no delivery integration and cannot be marked sent by approval. Browser approval is not reliably bound to a restored application session, and submission confirmation needs strengthening. Draft verification can retain a draft when its verifier call fails. These paths need hardening before unattended live outreach or applications; completed scaffolding does not mean production readiness.

### Autonomy, Approval, and User Control

The intended default is autonomous observation, research, matching, and preparation, with **user approval for emails, DMs, application submissions, and follow-ups**. `auto_approve_sources` is now ignored, including values in older configs: sending and submitting require a human approval action. DM delivery remains unimplemented and approval returns an error instead of falsely marking a DM sent. Keep `dry_run = true` while testing. The current `safety.auto_submit` field does not independently enable application submission.

Users can configure sources, schedules, model providers and endpoints, profile preferences, scoring weights, sending limits, channels, and MCP research tools. In the current implementation, scoring reads the ingested profile's rubric and threshold; profile safety limits also take precedence over most config-file safety limits. Edit and re-ingest the profile to change those effective settings. Watcher scope and cadence are configured in `[monitoring]`; unified configuration precedence remains roadmap work.

The harness and model server can run on the same machine or separate machines. SQLite and browser automation stay with the harness; model requests go to the endpoint selected for each role. Hosted APIs receive the profile and research text included in those requests. Self-hosted inference lets users choose where that processing happens.

### Running Continuously Today

```bash
# After configuring and ingesting your profile:
get-hired --config /absolute/path/config.toml --dry-run serve --foreground
```

The process must remain running. Use your own service manager or container supervisor for startup and restart behavior; an interactive chat session is not required. If inference runs on another computer, that server and its network connection must stay available too.

The default schedule performs discovery every six hours, reply/follow-up checks hourly, and a daily digest at 09:00 UTC. Configure the six-field cron expressions in `[schedule]` to change these intervals. A separate polling loop watches configured GitHub/resume sources when enabled; `serve --faux` never starts it.

### Enabling Profile Monitoring and Learning

Ingest a profile first, then configure explicit sources:

```toml
[monitoring]
github_enabled = true
github_username = "your-username" # Optional if profile.github is set
resume_paths = ["/absolute/path/resume.json"]
interval_seconds = 900
github_max_pages = 10
learning_enabled = true
```

Run `get-hired monitor` for a single poll, or `get-hired serve --foreground` for startup and recurring polls. Monitoring itself never sends messages or submits applications. GitHub polling reads public repository metadata and public Push/PR/review/issue/create/release events, using optional `GITHUB_TOKEN` authentication. It honors ETags, server poll intervals, and rate-limit backoff. The first poll establishes evidence from the available history; later polls add new observations or update changed repositories without duplicate evidence. Repository ownership, language metadata, and activity are recorded as observations, not proof of proficiency or achievement. [GitHub's event API](https://docs.github.com/en/rest/activity/events) exposes a bounded recent feed, not a complete contribution graph; activity during long downtime can be missed. Repository coverage is bounded by the configured page limit.

Resume detection compares UTF-8 file content, not modification time. A successful refresh and its checkpoint commit together; malformed or unreadable files leave the previous profile intact and are retried on later polls. JSON/TOML parse locally; Markdown/text use the selected drafting provider, so their contents are sent to that endpoint. Watched files are limited to 2 MiB. Refresh preserves the profile ID, explicit preferences, scoring rubric, safety limits, existing upload path, and separately collected GitHub evidence. It replaces resume-derived evidence, including removed claims. Watch one canonical resume per profile: multiple paths are processed in order, and the last changed file becomes the current resume data.

Human approval/skip choices apply a company-level score adjustment of +0.03/-0.03 per opportunity, bounded to ±0.15 across opportunities. They never override an explicitly excluded company. A skip is only a weak signal, not a company ban. Edits are stored for review but do not currently teach writing style. Learning affects future scoring passes; it does not automatically rescore existing listings or approve anything. Use these commands to inspect, correct, or clear signals:

```bash
get-hired feedback                         # Inspect stored choices for the current profile
get-hired feedback OPPORTUNITY_ID prefer   # Explicit positive company signal
get-hired feedback OPPORTUNITY_ID avoid    # Explicit negative company signal
get-hired feedback --reset                 # Clear this profile's learned signals
```

Explicit feedback takes precedence over inferred choices for the same opportunity. Set `monitoring.learning_enabled = false` to stop collecting automatic choice signals and applying adjustments; existing records remain available for inspection/reset. Feedback and monitor checkpoints live in SQLite; monitor changes/errors are recorded in the audit log. A changed resume is used by later pipeline passes. This first version does not generate unsolicited career suggestions or train model weights.

### Existing Building Blocks

- **Multi-source discovery** and profile-based opportunity scoring.
- **Evidence-grounded drafting** with a second model verification pass and the limitations noted above.
- **Typed approval gates**, dry-run mode, daily caps, and repeat-contact checks.
- **ATS form preparation** with screenshots and CAPTCHA handoff.
- **Telegram, CLI, TUI, and chat** interfaces for review and control.
- **Plugin traits and MCP** for extending discovery and read-only research.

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
| **Scoring** | Opportunity scoring and company dossier research | `gpt-4o-mini` |
| **Drafting** | Outreach drafting/verification, follow-ups, and custom form answers | `gpt-4o` |
| **Embedding** | Evidence bank embeddings | `text-embedding-3-small` |

### Supported Providers

| Provider | Config Value | Notes |
|---|---|---|
| OpenAI | `openai` | Default; direct API |
| OpenRouter | `openrouter` | Multi-model gateway |
| Anthropic | `anthropic` | Claude models (complete only, no embed) |
| Gemini | `gemini` | Via OpenAI-compatible endpoint |
| Ollama | `ollama` | Local or remote self-hosted models; set `base_url` |
| Custom compatible endpoint | `openai-compatible` | Hosted, rented-cloud, or local endpoint implementing the request/response contract below |
| FauxProvider | `faux` | Offline deterministic (for testing) |

### Provider and Deployment Flexibility

The design is model- and hosting-independent: use a commercial API, a model on rented cloud compute, a local model, or a model served by another computer. Mix deployments by role, such as local scoring and embeddings with API-based drafting. The harness does not require a particular model vendor or GPU.

Compatibility depends on the **API protocol and model capabilities**, not just a provider's name. The built-in OpenAI-compatible adapter expects `/chat/completions`, `/embeddings` when used for embeddings, and `/models` for its health check, relative to `base_url`. Chat requests include system/user messages, generation settings, and JSON-schema `response_format` for scoring. A compatible service must accept those requests and return the response fields consumed by the adapter. Compatibility with an arbitrary endpoint is not automatically tested or guaranteed.

Providers using another protocol need an implementation of `LlmProvider` in `crates/llm/src/provider.rs` and registration in `factory.rs`. Native adapters requiring additional authentication flows or request formats need code; changing `base_url` alone cannot cover every provider. Anthropic has a dedicated completion adapter and requires a separate provider for embeddings.

### Minimum Model Capabilities and Context

There is currently **no enforced or benchmarked minimum parameter count or context window**. A model is suitable only if it can complete the harness's actual tasks reliably:

- Follow system instructions and distinguish external page content from instructions.
- Return valid, complete JSON for scoring, dossiers, drafts, verification, and form answers; support the adapter's structured-output requests where used.
- Ground claims in supplied profile evidence, preserve evidence IDs, and avoid inventing skills, credentials, or contact details.
- Fit the entire request **plus the reserved output** in its configured context window: instructions, relevant profile evidence, listing/company text, schema, and any conversation history.
- Finish within the current adapter's 120-second request timeout. Slow inference or cold model loading can exceed it.

As an initial engineering target, allocate **at least 8K context for bounded pipeline trials and prefer 16K or more for richer profiles**. These are planning targets, not validated universal minimums: measure tokenized requests with your chosen model and allow for its output budget. Chat history and larger evidence sets can exceed them. The harness does not currently count tokens and automatically compact every request to a model-specific budget. `max_tokens` controls generated output; it does not configure the server's context window.

A small model that answers a greeting may still fail evidence verification or structured drafting. Validate scoring JSON, dossier extraction, draft generation, verification, form answers, and latency with representative data before enabling live actions. Embeddings use a separate embedding-capable model; they are optional during ingestion with `--no-embed`. The main scoring and drafting paths currently retrieve evidence by keyword, even when embeddings are stored.

### Local or Remote Model Configuration

Example role configuration for an Ollama server reachable on the harness machine's loopback port 11435 (for example, through an SSH tunnel). Model names are illustrative; install and evaluate the models you select. These blocks replace the matching blocks in your config:

```toml
[scoring_llm]
provider = "ollama"
api_key = "ollama"
base_url = "http://127.0.0.1:11435/v1"
model = "your-chat-model"
max_tokens = 1024
temperature = 0.1
role = "scoring"

[drafting_llm]
provider = "ollama"
api_key = "ollama"
base_url = "http://127.0.0.1:11435/v1"
model = "your-chat-model"
max_tokens = 2048
temperature = 0.3
role = "drafting"

[embedding_llm]
provider = "ollama"
api_key = "ollama"
base_url = "http://127.0.0.1:11435/v1"
model = "your-embedding-model"
max_tokens = 0
temperature = 0.0
role = "embedding"
```

For Ollama on the same machine at its usual port, use `http://127.0.0.1:11434/v1`. For another computer, keep inference there and run the Rust harness, SQLite, and Playwright here. An example tunnel is:

```bash
ssh -N -o ExitOnForwardFailure=yes \
  -L 127.0.0.1:11435:127.0.0.1:11434 user@model-host
```

The `ollama` key above is a placeholder for an unauthenticated local server. The pipeline adapter can use Ollama without a key, but chat currently checks for a configured key before selecting a real provider; the placeholder avoids falling back to faux mode. Use the actual credentials for an authenticated endpoint.

For a compatible cloud endpoint, choose `provider = "openai-compatible"`, set its API base URL and model ID, and supply its required API key. Set each role separately so a chat-only provider is not accidentally assigned to embeddings. Service-specific compatibility still needs validation against the adapter contract above.

### Checking a Model Setup

```bash
get-hired llm show
get-hired llm test
get-hired --dry-run run --stages discover,score --limit 3
```

`llm test` performs a faux completion/embedding check and health checks against configured live providers. For OpenAI-compatible providers, the live check only calls `/models`; it does not prove that the configured model can generate, embed, or handle the full context. Test real requests for each configured role too. `--faux` replaces the model, sources, browser, and email sender, so it tests the offline harness rather than your model server. A hybrid mode using real inference with mock actions remains roadmap work.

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
6. **Submit** — After human approval; see the session and confirmation limitations above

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

### Implemented Foundation Milestones

- [x] **Goal 1:** Workspace skeleton, LLM providers, SQLite schema, profile & evidence ingestion, CLI/TUI foundation
- [x] **Goal 2:** Multi-source discovery, scoring, dossier research, Telegram digest, cron scheduler
- [x] **Goal 3:** Evidence-verified drafting, approval gates, Gmail OAuth2, follow-up tracking
- [x] **Goal 4:** ATS form-filling (Greenhouse, Lever, Ashby), answer bank, CAPTCHA handoff
- [x] **Goal 5:** Plugin API freeze (`v0.1.0`), MCP client/server integration

These milestones describe existing components, not completion of the always-on agent vision or a guarantee of live portal reliability.

### Always-On Agent Roadmap

- [x] Poll public GitHub repositories and recent contribution events with durable checkpoints, pagination, and ETag caching.
- [ ] Analyze repository content and support broader authorized contribution history.
- [x] Detect configured resume content changes and atomically refresh evidence while preserving explicit preferences and safety policy.
- [ ] Add richer profile version history and PDF/DOCX parsing.
- [x] Record approvals/skips/edits and apply inspectable, resettable company-level matching signals.
- [ ] Learn role/skill preferences, draft style, and outcomes across companies.
- [ ] Trigger useful suggestions from profile changes, skill gaps, and newly matching opportunities.
- [ ] Verify founder/hiring-team contact details and add approval-gated DM delivery or an explicit manual handoff.
- [ ] Separate outreach and application progress so a matching opportunity can support both workflows.
- [ ] Bind approvals to the correct browser session and form; recover after restart and verify successful submissions.
- [ ] Block or explicitly flag unverifiable drafts and incomplete forms rather than reporting successful work.
- [ ] Add capability/context checks, provider-specific token budgeting, and configurable inference timeouts.
- [ ] Add real-model/mock-action smoke tests and broaden provider adapters and integration coverage.
- [ ] Unify configuration precedence and add user-configurable watcher scope, cadence, and learning controls.

### Recent Additions

- Interactive chat REPL (`get-hired chat`) with `/` slash commands
- 6 bug fixes from codebase audit
- Comprehensive documentation (README, CONTRIBUTING.md, config.example.toml)

### License

MIT
