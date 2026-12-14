# get-hired

**A self-hosted, always-on career agent with a Rust harness, persistent memory, and human approval for external actions.**

Give get-hired your experience, career goals, job sources, and preferred models. It discovers opportunities, ranks them against your evidence, researches companies and people, prepares outreach and supported applications, and tracks replies. Run it as a service; review its work through the CLI, Telegram, or terminal dashboard.

Your profile, evidence, decisions, application sessions, and delivery records live on your machine. Models are replaceable: use a hosted API, a local inference server, or an endpoint on another computer. Learning updates inspectable local memory and preferences; it does not fine-tune model weights.

[Quick start](#quick-start) · [Live setup](#set-up-your-own-agent) · [Always-on operation](#run-continuously) · [Commands](#command-reference) · [Operations guide](docs/operations.md) · [Architecture](docs/architecture.md) · [Verification](docs/verification.md)

## What the agent does

| Workflow | Behavior |
|---|---|
| Understand your work | Ingest JSON/TOML profiles or text, Markdown, PDF, and DOCX resumes; watch configured resumes; keep dated profile versions. |
| Observe GitHub | Collect public activity by default; optionally inspect authorized private repositories, README/content metadata, and paginated authored commit history. |
| Find relevant work | Discover YC companies, HN hiring posts, Greenhouse, Lever, Ashby, Workable, RSS/Atom feeds, and optional Remotive listings; deduplicate and track observations. |
| Improve matching | Apply bounded company, role, and skill signals from your choices and recorded outcomes; preserve explicit exclusions. |
| Offer suggestions | Store suggestions from new evidence, skill gaps, and matching opportunities. |
| Research recipients | Keep contact addresses and profile URLs only when observed near the named person in a fetched page or original listing; save source provenance. |
| Prepare outreach | Generate short messages from your evidence; separately verify candidate claims; use recent human edits as style examples. Verification errors block delivery. |
| Prepare applications | Fill Greenhouse, Lever, and Ashby forms, check required fields, save review screenshots and isolated session state, and require approval of the reviewed form. |
| Act with approval | Send email through Gmail; require a confirmation receipt for browser submission; hand social DMs to you for manual delivery. |
| Track progress | Detect email replies, cancel due follow-ups, prepare follow-up drafts, store audit events, and recover durable work after restart. |

An opportunity can have both an outreach draft and an application. Each has its own review state.

External services define practical boundaries. GitHub exposes finite, permission-bound history; job boards change; scanned PDFs need OCR; some application forms require manual work; LinkedIn/X messages use an explicit manual handoff. A running process and available integrations are required for continuous operation. No software can guarantee permanent availability or eliminate future maintenance of third-party integrations.

## Single-file installation: Windows and Linux

Download the file for your system. Each launcher contains the application source, installs prerequisites, builds get-hired, and opens the Get Hired console. First-run setup guides you through provider, model, profile, and delivery mode. Git and Docker are optional.

| System | File | Start |
|---|---|---|
| Windows 10/11 x64 | [Get-Hired-Windows.cmd](Get-Hired-Windows.cmd) | Double-click |
| Debian/Ubuntu and Arch families | [Get-Hired-Linux.run](Get-Hired-Linux.run) | `chmod +x Get-Hired-Linux.run && ./Get-Hired-Linux.run` |

Choose local Ollama, a hosted model API, or the offline demo. Setup collects your factual profile, model choices, discovery sources, monitoring, schedules and safety limits. It pulls selected missing Ollama models before use. For an RTX 4080 with 16 GB VRAM and 48 GB RAM, start with `qwen2.5:14b-instruct` for scoring/drafting and `qwen3-embedding:0.6b` for embeddings; `qwen2.5:7b-instruct` is a smaller chat option.

After setup, use the console to change configuration and connect your phone:

```text
/settings
/setup profile
/setup models
/model drafting qwen2.5:7b-instruct
/settings set safety.daily_email_cap 5
/connect
/remote
/links
/status
/help
```

For Telegram, create a bot with BotFather, enter its token at the hidden prompt, then open the one-time pairing link and press Start. Choose True in `/remote` to keep the agent on and receive Telegram updates after closing chat. The worker runs on the same computer, which must stay awake and connected. For startup at sign-in, use the platform launcher’s supervised service.

See the [Windows guide](docs/windows.md), [Linux guide](docs/linux.md) and [interactive CLI guide](docs/interactive-cli.md) for installation, every setup option, credentials, model changes, service controls and troubleshooting. This is get-hired's own interface and model harness.

For downloads that start without a Rust build, see [native executables and npm/pip packages](docs/distribution.md).

## Quick start

This walkthrough uses deterministic offline models, sources, email, and browser adapters. It makes no network calls to discovery, inference, or delivery services.

```bash
git clone https://github.com/Naseer-010/Get-hired.git
cd Get-hired
cargo build --release --bin get-hired
cargo install --path crates/cli --locked

# Create configuration, SQLite storage, and a sample profile.
get-hired init

# Create an editable profile in this directory.
get-hired profile template -o profile.json
# Replace the sample information with your own.
get-hired profile ingest profile.json --faux --no-embed

# Explore a complete offline pass.
get-hired --dry-run run --faux --send-digest
get-hired status
get-hired drafts list
get-hired apply list
get-hired chat --faux
```

`--faux` is a per-command offline mode. It is distinct from `--dry-run`: a dry run with real providers can fetch listings, call models, and fill browser forms, while preventing email delivery and application submission. Simulated approvals keep real delivery states pending.

## Requirements and installation

- A recent stable Rust toolchain; the code uses Rust 2021. Build with the checked-in `Cargo.lock`.
- Node.js 20+ and Playwright Chromium for live browser applications.
- `pdftotext` from Poppler for PDF extraction; Python 3 for DOCX extraction.
- SQLite is bundled; no database server is required.

```bash
cargo install --path crates/cli --locked

# Browser integration; optional when [apply].enabled = false.
cd sidecar/playwright
npm install
npx playwright install chromium
cd ../..

# Debian/Ubuntu, when importing PDF/DOCX resumes:
sudo apt-get install poppler-utils python3
```

The Rust binary does not embed the Node sidecar. Keep the checkout available, or copy `sidecar/playwright` including its installed dependencies to a stable directory. Set `apply.sidecar_script` to an absolute path before running from another directory or a service. You can select an existing Chrome/Chromium binary with `apply.chrome_path`.

## Set up your own agent

### 1. Configure your profile

```bash
get-hired profile template -o profile.json
# Edit identity, skills, experience, projects, and preferences.
get-hired profile ingest profile.json --no-embed
get-hired profile show
get-hired profile evidence -q "Rust"
```

JSON and TOML parse locally. Other supported formats extract text locally and then send that text to your configured drafting model for structured parsing. Review the parsed profile, especially contact details and project claims. Import a revised profile whenever you want to correct it. `--no-embed` uses keyword evidence search without contacting the embedding model.

Set `resume_path` in a JSON profile to the absolute PDF/DOCX file to upload with applications. PDF/DOCX ingestion sets that path automatically. Input files and extracted text are bounded to 2 MiB; PDF extraction needs a text layer. Use one canonical watched resume per profile: changed files are processed in configured order.

Career preferences such as `remote_only`, target roles, locations, interests, and excluded companies belong in the profile. Runtime limits and scoring weights come from the resolved configuration. Re-ingesting a profile with the same email preserves the stored identity and feedback scope. Preserve the profile `id` when changing your email.

### 2. Choose your models

```bash
get-hired config path
get-hired llm show
```

Edit the config at the reported path. Each model role has an independent provider, model, endpoint, output budget, context capacity, and deadline:

```toml
[scoring_llm]
provider = "openai"
model = "gpt-4o-mini"
max_tokens = 1024
context_window = 32768
timeout_seconds = 120

[drafting_llm]
provider = "openai"
model = "gpt-4o"
max_tokens = 2048
context_window = 32768
timeout_seconds = 120

[embedding_llm]
provider = "openai"
model = "text-embedding-3-small"
role = "embedding"
max_tokens = 0
```

Supply credentials through `OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `ANTHROPIC_API_KEY`, or `GEMINI_API_KEY`, or the role-specific configuration/environment variables. Avoid committing credentials to the repository.

| Provider | Protocol and configuration |
|---|---|
| `openai` | OpenAI-compatible chat completions and embeddings. |
| `openrouter` | OpenAI-compatible API with OpenRouter's default endpoint. |
| `anthropic` | Native Messages API; configure a different embedding provider. |
| `gemini` | Gemini's OpenAI-compatible endpoint; uses `GEMINI_API_KEY`. |
| `gemini-native` | Native `generateContent` and `embedContent`; uses `GEMINI_API_KEY`. |
| `ollama` | OpenAI-compatible endpoint at `http://localhost:11434/v1`; no key needed locally. |
| `openai-compatible` | Set `base_url` explicitly for another server. |
| `faux` | Deterministic offline test adapter. |

For local inference, choose models already installed on your server:

```toml
[drafting_llm]
provider = "ollama"
base_url = "http://localhost:11434/v1"
model = "YOUR_INSTALLED_CHAT_MODEL"
max_tokens = 2048
context_window = 32768
timeout_seconds = 180
supports_structured_output = false
```

`supports_structured_output = false` supplies JSON schema instructions in the prompt instead of requesting a native schema response. The model must still reliably produce valid JSON and grounded text. `supports_embeddings = false` rejects embedding requests for endpoints that cannot serve them. Embedding models are separate from chat models.

The harness reserves output tokens and protocol overhead, counts input conservatively at one UTF-8 byte per token, and rejects oversized input instead of silently removing evidence. Set `context_window` to a capacity supported by your model/server. Deadlines bound requests; truncated, empty, or blocked completions fail. Capability flags are declarations, not automatic discovery of every server feature; probe the configured models:

```bash
get-hired llm test
get-hired doctor --probe-models
```

`doctor --probe-models` makes inference requests, so normal provider charges apply. It sends no outreach or applications. The provider test and diagnostics report failures instead of silently substituting an offline model.

### 3. Select job sources

```bash
get-hired sources toggle yc true
get-hired sources toggle hn true
get-hired sources add greenhouse COMPANY_BOARD_SLUG
get-hired sources add lever COMPANY_SLUG
get-hired sources add ashby COMPANY_BOARD_SLUG
get-hired sources add workable COMPANY_ACCOUNT
get-hired sources add rss https://example.com/jobs.rss
get-hired sources add keyword rust
get-hired sources list
get-hired sources test greenhouse --limit 5
```

Configure only sources relevant to your search. Board identifiers are the slugs in each employer's public board URL. RSS/Atom can cover additional publishers without a new adapter. Remotive is opt-in through `[sources].remotive_enabled`.

### 4. Enable monitoring and memory

```toml
[monitoring]
resume_paths = ["/absolute/path/resume.json"]
resume_check_seconds = 5
interval_seconds = 900
learning_enabled = true

github_enabled = true
github_username = "YOUR_GITHUB_USERNAME"
github_max_pages = 10
github_content_enabled = true
github_history_enabled = true
# Optional limits and explicit additional repositories:
# github_history_since = "2025-01-01T00:00:00Z"
github_repositories = ["OWNER/REPOSITORY"]
# Private access requires a token and separate explicit consent:
github_private_enabled = false
```

```bash
get-hired monitor
get-hired profile history
get-hired suggestions
get-hired feedback
get-hired feedback OPPORTUNITY_ID prefer
get-hired feedback OPPORTUNITY_ID interviewed
get-hired feedback OPPORTUNITY_ID offer
get-hired feedback --reset
```

`GITHUB_TOKEN` can authenticate read requests; use only permissions required for your authorized repositories. Private collection stays disabled until `github_private_enabled = true`. Private repository content sent for model-assisted drafting or scoring goes to the configured endpoint like other evidence.

GitHub observations preserve source links and dates. Repository ownership, languages, README text, and file names are observations, not proof that you wrote every line or possess every listed skill. Recent event feeds have API retention limits; paginated commit history is bounded by configured pages and only covers observed or explicitly configured repositories. This cannot reconstruct inaccessible or deleted history.

Approvals, skips, edits, replies, and recorded outcomes influence future matching. Company adjustments are bounded to ±0.15; cross-company role/skill adjustments are separately bounded. Explicit choices take precedence over inferred choices for the same opportunity, and excluded companies remain excluded. `rejected` is a weak negative signal. Supported explicit outcomes are `replied`, `interviewed`, `offer`, `rejected`, and `withdrawn`. Turn learning off to stop automatic collection and application; inspect or reset stored signals separately.

### 5. Connect Gmail and Telegram

For Gmail, enable the Gmail API in Google Cloud and create an OAuth client of type **Desktop app**. In Get Hired, choose Gmail from `/connect`. Enter the client ID, hidden client secret, and sender address. Open the displayed Google consent link and sign in as that sender.

The agent keeps drafts in its workspace. Use `/drafts show <id>` to review the recipient, subject, and message, then use `/approve draft <id>` or approve from the Telegram card. Dry run simulates approval. Live mode sends the approved message through Gmail.

The refresh token is saved in your protected configuration. Google Cloud controls test-user access and token expiry. Shell equivalents are `get-hired gmail setup`, `get-hired gmail auth`, and `get-hired gmail test`.

For Telegram, create a bot with `@BotFather` and use verified interactive pairing:

```bash
get-hired link telegram
# Enter the hidden bot token, open the one-time link and press Start.
# An existing known chat can also be selected with --chat-id ID.
get-hired telegram test --send-sample
```

Only the configured chat can control the bot. It sends digests, approval cards, screenshots, and CAPTCHA notices. Commands include `/status`, `/digest`, `/run`, `/pause`, `/resume`, `/cancel`, and `/help`. Telegram is optional; CLI review works without it.

### 6. Review real work, then enable delivery

Keep dry-run enabled for your first real-source pass:

```bash
get-hired doctor
get-hired --dry-run run --limit 10
get-hired drafts list
get-hired drafts show DRAFT_ID
get-hired apply show APPLICATION_ID
```

Live preparation may contact sources and models and upload your resume into a browser form. Read the full draft, recipient, evidence, filled values, and screenshot before approving. Unknown required or sensitive answers block a form instead of being invented. Seed recurring answers explicitly:

```bash
get-hired answers add "work authorization" "YOUR_TRUTHFUL_ANSWER" --sensitive
get-hired answers add "sponsorship" "YOUR_TRUTHFUL_ANSWER" --sensitive
get-hired answers match "Do you require sponsorship?"
```

When your integrations and review workflow are ready:

```bash
get-hired config set-dry-run false
get-hired drafts approve DRAFT_ID
get-hired apply approve APPLICATION_ID
```

An approval is a real external action in live mode. Human approval remains mandatory: legacy `auto_approve_sources` and `safety.auto_submit` do not bypass it. Drafts are checked against current evidence before real email delivery. Daily caps and repeat-contact checks apply. The top-level `dry_run`, `[safety].dry_run`, and `--dry-run` are combined conservatively: any enabled dry-run switch prevents delivery; `config set-dry-run false` updates both stored switches.

Social DMs use an operator handoff:

```bash
get-hired drafts handoff DRAFT_ID
# Review and send the exported message yourself in LinkedIn/X.
get-hired drafts complete DRAFT_ID --receipt "URL or your delivery note"
```

The receipt records your report of manual delivery; it is not an automated platform confirmation. Approving a DM does not pretend to send it.

## Run continuously

```bash
get-hired --config /absolute/path/config.toml serve --foreground
```

The server starts scheduled work and configured observers. Chat and the TUI are optional interfaces; closing them does not replace a supervised server. Default schedules use six fields, seconds first, in UTC:

| Job | Default |
|---|---|
| Discovery, scoring, research, drafts, applications | Every six hours: `0 0 */6 * * *` |
| Replies and due follow-up preparation | Hourly: `0 0 * * * *` |
| Digest | 09:00 UTC daily: `0 0 9 * * *` |

Resume change checks run separately from slower GitHub polling. Checkpoints, evidence, approvals, receipts, and the pause switch survive restarts. Review cards bind approval to the displayed draft revision; edit a draft and review its new revision before approval. Failed observation does not replace a valid profile; later polls retry it. `serve --faux` runs offline and does not start live profile watchers.

For Linux startup and restart supervision, install the provided user service:

```bash
# Run from the checkout; the unit uses target/release/get-hired.
cargo build --locked --release --bin get-hired
bash deploy/install-service.sh \
  --repo "$PWD" \
  --config "$HOME/.config/get-hired/config.toml"
systemctl --user status get-hired
journalctl --user -u get-hired -f

# Optional: continue running after logout and start at boot.
sudo loginctl enable-linger "$USER"
```

Pass model credentials to the service using its documented environment file or a systemd override; shell exports do not automatically reach the user service. For containers, see [the operations guide](docs/operations.md). Run one supervised instance per database. Back up the database, configuration, and browser artifacts before upgrades.

## Command reference

Use `get-hired COMMAND --help` for exact flags. IDs are shown by list commands; use full IDs for scripts.

| Command | Purpose |
|---|---|
| `init [directory]` | Initialize local configuration and storage. |
| `profile template/ingest/show/evidence/history` | Manage identity, resume evidence, and snapshots. |
| `sources list/add/remove/toggle/test` | Configure and preview discovery. |
| `monitor` / `suggestions` | Poll authorized profile sources once / inspect suggestions. |
| `feedback [opportunity-id choice] [--reset]` | Inspect, record, or clear matching signals. |
| `run [--stages discover,score,research,draft,apply,track,digest] [--faux]` | Execute a bounded pass. |
| `setup [section]` / `settings [show/get/set]` | Guided onboarding and persistent typed settings. |
| `model [role] [model]` | Change a model; pull missing Ollama weights. |
| `link telegram [--chat-id ID]` / `unlink telegram` | Pair or disconnect mobile approval notifications. |
| `serve --foreground [--faux]` | Run scheduler and observers continuously. |
| `drafts list/show/edit/approve/skip/handoff/complete` | Review and deliver outreach. |
| `apply list/show/prepare/approve/skip/complete` | Inspect, refresh, or complete application work. |
| `answers add/list/match` | Maintain approved answers. |
| `actions list/retry/reconcile` | Resolve uncertain email sends after inspecting Gmail. |
| `doctor [--probe-models]` | Validate setup and optionally exercise configured models. |
| `llm show/set-key/test` | Configure and check inference. |
| `gmail setup/auth/test/show` | Configure email authorization. |
| `telegram setup/test/digest` | Configure notification and review. |
| `status` / `audit [--limit 50]` | Inspect progress and durable audit events. |
| `config path/show/generate/set-dry-run` | Inspect and manage configuration. |
| `export [all|opportunities|drafts|applications|answers|evidence|audit|profile]` | Export JSON or CSV. |
| `chat [--faux]` / `tui [--faux]` | Interactive chat and setup. |
| `dashboard [--faux]` | Terminal queue, résumé and review dashboard. |
| `plugins` / `mcp add/list/test/remove/serve` | Inspect extensions and configure research tools. |

Type `/` for the command picker. Use `/setup` for guided settings, `/connect` for Gmail and Telegram, `/mcp` for tool servers, and `/profile` for your résumé summary. Ask for a search update in chat or open `/dashboard` to review the queue. External actions require explicit approval.

## Configuration reference

Resolution order is **built-in defaults → TOML file → environment → explicit CLI flags**. The default file is `~/.config/get-hired/config.toml`; use `GET_HIRED_CONFIG` or `--config` to select another. Nested environment keys use a double underscore after the prefix and between sections:

```bash
export GET_HIRED__DRAFTING_LLM__API_KEY='YOUR_KEY'
export GET_HIRED__MONITORING__GITHUB_ENABLED=true
```

A running `serve` validates configuration-file changes roughly once a second, drains approved actions and rebuilds its workers with the new settings. Invalid changes retain the last working configuration. Database-path and startup-environment changes require a controlled service restart. Individual CLI commands load settings on each invocation. See [interactive configuration](docs/interactive-cli.md#configuration-reload).

Paths inside TOML are literal: use absolute paths; `~` and shell variables are not expanded there. Default storage follows `XDG_DATA_HOME` or `~/.local/share/get-hired`. See [config.example.toml](config.example.toml) for every setting. Runtime safety limits and scoring rubric come from configuration; personal preferences and evidence come from the ingested profile.

## Privacy and trust boundaries

- SQLite stores profiles, evidence, decisions, contact provenance, drafts, outcomes, and audit data locally. Screenshots and session state can contain personal data.
- Config files may contain OAuth refresh tokens, bot tokens, and API keys. Unix config writes use restrictive permissions. Do not publish configs, exports, screenshots, or browser session folders.
- Hosted models receive the profile/evidence/research text included in requests. Local or private model hosting lets you control where that processing happens.
- Resume parsing is model-assisted for unstructured formats. Review the resulting facts before relying on them.
- Public contact provenance confirms where a value was observed; it does not guarantee mailbox ownership, deliverability, or current employment.
- Research tools receive no send or submit capability. MCP child processes execute on your machine: configure trusted servers and give research only read-only tools.
- CAPTCHA challenges are never solved or bypassed. Finish them yourself, then record a manual submission receipt.

## Extensions and development

Ten workspace crates separate domain types, persistence, models, sources, outreach, applications, channels, orchestration, the plugin API, and the CLI. Add a `Source`, read-only `Tool`, `Hook`, or `Channel` implementation through the registry. The plugin API is versioned at `0.1.0`; Rust extensions are registered in code, rather than dynamically loading arbitrary binaries.

```bash
# Requires uvx (provided by uv).
get-hired mcp add fetch uvx --arg mcp-server-fetch
get-hired mcp test fetch
get-hired mcp serve
```

The example uses the [official Fetch MCP server](https://github.com/modelcontextprotocol/servers/blob/main/src/fetch/README.md); install `uv`/`uvx` before enabling it. The exposed stdio MCP server is read-only: status, opportunities, evidence, drafts, applications, and answer-bank inspection. See [architecture](docs/architecture.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
node --check sidecar/playwright/index.mjs
cd sidecar/playwright && npm test
```

An optional real-model/mock-action smoke test is deliberately excluded from normal offline tests:

```bash
GET_HIRED_SMOKE_PROVIDER=ollama \
GET_HIRED_SMOKE_MODEL=YOUR_INSTALLED_CHAT_MODEL \
cargo test -p get-hired-outreach --test model_smoke -- --ignored --nocapture
```

Set `GET_HIRED_SMOKE_BASE_URL` or `GET_HIRED_SMOKE_API_KEY` when needed. This test calls the selected real model and routes delivery exclusively to an in-memory mock email sender. It does not validate a live employer portal or send real mail.

## License

MIT.

## Verification

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo build --locked --bin get-hired
python3 scripts/smoke.py
cd sidecar/playwright && npm ci && npx playwright install chromium && npm test
```

For container verification, build the image and run `python3 scripts/container_smoke.py --image get-hired:local`; see the [operations guide](docs/operations.md#containers).

The isolated smoke test exercises onboarding, a full offline pass, dry-run approval, configuration overrides, the single-instance service lock, and graceful SIGTERM shutdown. Browser tests use local fixture forms in real Chromium. The optional real-model test in `crates/outreach/tests` makes inference requests with mock email delivery; authenticated Gmail, Telegram, private GitHub, and employer portals need your own credentials and an integration check in your deployment.
