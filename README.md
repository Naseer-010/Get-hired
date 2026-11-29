# get-hired

An agentic, Rust-native job search and startup outreach harness built around a durable SQLite pipeline, type-safe human approval gates, an evidence-grounded claim bank, and Telegram/TUI control.

> **Current Status — Goal 4 Complete (Weeks 4–5):** Automated ATS application form-filling implemented for **Greenhouse, Lever, and Ashby** via a single-instance Node.js Playwright Chromium sidecar, pre-submit filled-form screenshot approval cards in Telegram (`Approve` / `Skip`), passive CAPTCHA detection & handoff pause (never bypasses CAPTCHAs), one-time Telegram / CLI **Answer Bank** persistence for sensitive/custom questions, type-safe `submit_application(driver, Approved<SubmitRequest>)`, plus `apply` / `answers` CLI commands and the **`[4] Applications`** TUI tab. Safe `dry_run = true` remains enabled by default.

---

## Architecture

```text
               ┌────────────── Telegram / CLI / TUI (Channel trait) ──────────────┐
               │ digests · approve/edit/skip · filled screenshots · captcha pause │
               └────────────────▲──────────────────────────────┬──────────────────┘
                                │ events                       │ commands
┌────────────┐   ┌──────────────┴──────────────────────────────▼──────────────────┐
│ Sources    │──▶│ Pipeline (durable state machine, SQLite)                       │
│ (plugins)  │   │ Discover → Dedupe → Score → Research → Draft / Fill Form →     │
└────────────┘   │ [Approval gate] → Send / Submit → Track → Follow-up            │
                 └──────┬───────────────────┬──────────────────┬──────────────────┘
                        │                   │                  │
                  LLM providers      Browser sidecar     Evidence & Answer
                  (trait + faux)    (Playwright 1-tab)   Banks (SQLite)
```

### Workspace Crates & Sidecar

| Crate / Component | Purpose | Status |
| :--- | :--- | :--- |
| `get-hired-core` | Domain types (`Opportunity`, `Contact`, `Draft`, `Application`, `Dossier`), `ApprovalGate` & `Approved<T>`, `EvidenceBank`, `UserProfile` (`resume_path`), events, and extension traits (`Source`, `Tool`, `Hook`, `Channel`) | Implemented |
| `get-hired-llm` | `LlmProvider` trait, OpenAI-compatible adapter (OpenAI, OpenRouter, Gemini OpenAI-compat, Ollama), Anthropic Claude adapter, provider factory, and deterministic `FauxProvider` | Implemented |
| `get-hired-store` | SQLite persistence via `sqlx` (14-table schema across `001` + `002` migrations, WAL mode, FIFO stage queries, repos for `opportunities`, `dossiers`, `contacts`, `drafts`, `applications`, `sent_messages`, `followups`, `pipeline_state`, `evidence`, `user_profile`, `audit_log`, `answer_bank`, `daily_stats`) | Implemented |
| `get-hired-sources` | YC Directory (`yc-oss` JSON API), HN Algolia ("Who is hiring"), Greenhouse, Lever, Ashby, Workable, Funding RSS (`feed-rs`), and `FauxSource` | Implemented |
| `get-hired-outreach` | Prompt-injection-delimited `OpportunityScorer`, read-only `DossierResearcher`, two-pass evidence-verified `MessageDrafter`, `FollowupGenerator`, `GmailClient` (OAuth2 + Base64URL MIME + reply detection) & `MockEmailSender`, and `SelectionCoachHook` | Implemented |
| `get-hired-apply` | ATS form adapters (`GreenhouseAdapter`, `LeverAdapter`, `AshbyAdapter`), single-instance `PlaywrightSidecar` & `MockBrowserDriver`, Answer Bank & LLM field resolver with sensitive-question protection, and `submit_application(driver, Approved<SubmitRequest>)` | Implemented |
| `sidecar/playwright` | Single-instance Node.js Playwright Chromium bridge (`open`, `fill`, `submit`, `close`, full-page screenshots, passive reCAPTCHA/hCaptcha/Turnstile/Altcha detection) | Implemented |
| `get-hired-channels` | Telegram (`teloxide`) channel with HTML digest formatter, screenshot `send_photo` approval cards (`Approve`/`Skip`), copy-paste DM cards, CAPTCHA handoff alerts, interactive Question -> Answer Bank prompting, `/pause`/`/resume`/`/status`/`/digest`, and `MockChannel` | Implemented |
| `get-hired-pipeline` | Durable state machine (`Discover -> Dedupe -> Score -> Research -> Draft / Apply -> [ApprovalGate] -> Send / Submit -> Track -> Follow-up -> Digest`), retry backoff, `/pause` kill switch, and `tokio-cron-scheduler` jobs | Implemented |
| `get-hired-cli` | `clap` CLI binary (`get-hired`), `figment` layered TOML/env config, profile/evidence ingestion, BYO API keys, `sources`, `drafts`, `apply`, `answers`, `gmail`, `run`, `serve`, `telegram`, `export`, and 7-tab `ratatui` TUI | Implemented |
| `get-hired-plugin-api` | Public extension traits & MCP (`rmcp`) integration | Stub (Goal 5) |

---

## Quickstart

### Prerequisites
- Rust toolchain (`1.85+` recommended for `teloxide 0.17`, `cargo`)
- Node.js `20+` and Google Chrome / Chromium (for live Playwright ATS form-filling via `sidecar/playwright`; install Playwright dependency inside `sidecar/playwright` via `npm install` when running live browser fills, or use `--faux` with `MockBrowserDriver`)
- *(Optional, faster builds on low-RAM machines)* `mold` linker and `sccache`

### Build & Test

```bash
node -c sidecar/playwright/index.mjs
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --bin get-hired
```

### 1. Initialize Workspace & Ingest Profile

```bash
get-hired init
get-hired profile template -o profile.json
get-hired profile ingest profile.json
get-hired profile evidence --query "rust"
```

### 2. Bring Your Own API Key (BYO Key)

Keys can be saved in `config.toml` or supplied via env vars (`OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, or `GET_HIRED__<SECTION>__API_KEY`).

```bash
get-hired llm set-key openrouter sk-or-... --role scoring --model openai/gpt-4o-mini
get-hired llm set-key anthropic sk-ant-... --role drafting --model claude-sonnet-4-20250514
get-hired llm test
```

### 3. Configure Sources, Telegram & Gmail OAuth2

```bash
# Discovery sources
get-hired sources add yc-batch W25
get-hired sources add greenhouse stripe
get-hired sources test yc --limit 5

# Telegram Bot API
get-hired telegram setup <BOT_TOKEN> --chat-id <CHAT_ID>
get-hired telegram test --send-sample

# Gmail OAuth2 (installed-app loopback flow)
get-hired gmail setup --client-id <CLIENT_ID> --client-secret <SECRET> --sender-email you@gmail.com
get-hired gmail auth
get-hired gmail test
```

### 4. Draft, Approve, Send & Track

```bash
# Run full offline faux flow (dry_run=true by default)
get-hired run --faux --send-digest

# Inspect and approve/edit/skip drafts from CLI
get-hired drafts list --status pending_approval
get-hired drafts show <DRAFT_ID_PREFIX>
get-hired drafts edit <DRAFT_ID_PREFIX> "Updated personalized note"
get-hired drafts approve <DRAFT_ID_PREFIX> --faux
get-hired drafts skip <DRAFT_ID_PREFIX>
```

### 5. Automated ATS Applications (Greenhouse, Lever, Ashby) & Answer Bank

Pre-seed sensitive/recurring answers or answer once in Telegram when prompted; fill forms safely up to the submit button with pre-submit screenshot verification:

```bash
# Pre-populate reusable answers for sensitive/custom questions
get-hired answers add "work authorization" "Yes, authorized to work" --sensitive
get-hired answers add "sponsorship" "No visa sponsorship required" --sensitive
get-hired answers list
get-hired answers match "Do you require work authorization?"

# Fill eligible Greenhouse/Lever/Ashby forms & generate screenshots
get-hired run --stages discover,score,research,apply --faux

# Review, approve (submits through ApprovalGate), complete (CAPTCHA), or skip
get-hired apply list --status pending_approval
get-hired apply show <APP_ID_PREFIX>
get-hired apply approve <APP_ID_PREFIX> --faux
get-hired apply complete <APP_ID_PREFIX>   # after manually finishing a CAPTCHA
get-hired apply skip <APP_ID_PREFIX>

# Export applications or answers
get-hired export applications --format csv
get-hired export answers --format json

# Switch dry-run off only when ready for live Gmail sending / live ATS submission
get-hired config set-dry-run false

# Start continuous scheduler + Telegram approval/command bot
get-hired serve --foreground

# Or manage everything interactively via the 7-tab TUI
get-hired tui
```

> **Note on CAPTCHAs:** If any ATS page displays a CAPTCHA or anti-bot gate, the Playwright sidecar never attempts to solve or bypass it — it saves a screenshot, pauses the application, and sends an alert with the URL to Telegram so you can finish it manually and click **Mark Submitted** (`get-hired apply complete <id>`).

---

## Roadmap (Build Order)

- [x] **Goal 1 (Days 1–3):** Workspace skeleton, `LlmProvider` + `FauxProvider`, SQLite schema & migrations, profile & evidence-bank ingestion, CLI/TUI foundation, BYO API keys.
- [x] **Goal 2 (Weeks 1–2):** YC, HN, ATS (`Greenhouse`, `Lever`, `Ashby`, `Workable`) & RSS sources, scoring rubric + read-only dossier research, Selection Coach hook, daily Telegram digest, cron scheduler, TUI Opportunities inspector.
- [x] **Goal 3 (Week 3):** Evidence-verified drafting + copy-paste DM drafts, Telegram/CLI/TUI `ApprovalGate` (`Approve` / `Edit` / `Skip` + `/pause`), Gmail OAuth2 sending (daily cap + no repeat contact), thread reply detection, and automatic follow-up tracking.
- [x] **Goal 4 (Weeks 4–5):** Automated form-filling sidecar for Greenhouse, Lever, and Ashby with screenshot approval, Answer Bank prompting, and passive CAPTCHA handoff.
- [ ] **Goal 5 (After):** Plugin API freeze and MCP (`rmcp`) tool ecosystem support.
