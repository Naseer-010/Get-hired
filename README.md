# get-hired

An agentic, Rust-native job search and startup outreach harness built around a durable SQLite pipeline, type-safe human approval gates, an evidence-grounded claim bank, and Telegram/TUI control.

> **Current Status — Goal 3 Complete (Week 3):** End-to-end outreach workflow implemented: evidence-verified message drafting (Email + copy-paste LinkedIn/X DMs), interactive Telegram & CLI/TUI approval gate (`Approve` / `Edit` / `Skip` + `/pause`), Gmail API v1 OAuth2 sending (daily cap + no repeat cold contact), thread reply detection, and automatic follow-up scheduling (`max_followups = 2`, `5d` interval). Safe `dry_run = true` remains enabled by default.

---

## Architecture

```text
               ┌────────────── Telegram / CLI / TUI (Channel trait) ──────────────┐
               │   digests · approve/edit/skip · captcha alerts · /pause          │
               └────────────────▲──────────────────────────────┬──────────────────┘
                                │ events                       │ commands
┌────────────┐   ┌──────────────┴──────────────────────────────▼──────────────────┐
│ Sources    │──▶│ Pipeline (durable state machine, SQLite)                       │
│ (plugins)  │   │ Discover → Dedupe → Score → Research → Draft →                 │
└────────────┘   │ [Approval gate] → Act (email / apply) → Track → Follow-up      │
                 └──────┬───────────────────┬──────────────────┬──────────────────┘
                        │                   │                  │
                  LLM providers       Tools (built-in,   Evidence bank
                  (trait + faux)      MCP, later WASM)   (profile + embeddings)
```

### Workspace Crates

| Crate | Purpose | Status |
| :--- | :--- | :--- |
| `get-hired-core` | Domain types (`Opportunity`, `Contact`, `Draft`, `Application`, `Dossier`), `ApprovalGate` & `Approved<T>`, `EvidenceBank`, `UserProfile`, events, and extension traits (`Source`, `Tool`, `Hook`, `Channel`) | Implemented |
| `get-hired-llm` | `LlmProvider` trait, OpenAI-compatible adapter (OpenAI, OpenRouter, Gemini OpenAI-compat, Ollama), Anthropic Claude adapter, provider factory, and deterministic `FauxProvider` | Implemented |
| `get-hired-store` | SQLite persistence via `sqlx` (14-table schema across `001` + `002` migrations, WAL mode, FIFO stage queries, repos for `opportunities`, `dossiers`, `contacts`, `drafts`, `sent_messages`, `followups`, `pipeline_state`, `evidence`, `user_profile`, `audit_log`, `answer_bank`, `daily_stats`) | Implemented |
| `get-hired-sources` | YC Directory (`yc-oss` JSON API), HN Algolia ("Who is hiring"), Greenhouse, Lever, Ashby, Workable, Funding RSS (`feed-rs`), and `FauxSource` | Implemented |
| `get-hired-outreach` | Prompt-injection-delimited `OpportunityScorer`, read-only `DossierResearcher`, two-pass evidence-verified `MessageDrafter`, `FollowupGenerator`, `GmailClient` (OAuth2 + Base64URL MIME + reply detection) & `MockEmailSender`, and `SelectionCoachHook` | Implemented |
| `get-hired-channels` | Telegram (`teloxide`) channel with HTML digest formatter, interactive `Approve`/`Edit`/`Skip` approval cards, reply alerts, `/pause`/`/resume`/`/status`/`/digest`, and `MockChannel` | Implemented |
| `get-hired-pipeline` | Durable state machine (`Discover -> Dedupe -> Score -> Research -> Draft -> [ApprovalGate] -> Send -> Track -> Follow-up -> Digest`), retry backoff, `/pause` kill switch, and `tokio-cron-scheduler` jobs | Implemented (Goal 3) |
| `get-hired-cli` | `clap` CLI binary (`get-hired`), `figment` layered TOML/env config, profile/evidence ingestion, BYO API keys, `sources`, `drafts`, `gmail`, `run`, `serve`, `telegram`, `export`, and 6-tab `ratatui` TUI | Implemented |
| `get-hired-apply` | Browser form-filling sidecar (Greenhouse, Lever, Ashby) | Stub (Goal 4) |
| `get-hired-plugin-api` | Public extension traits & MCP (`rmcp`) integration | Stub (Goal 5) |

---

## Quickstart

### Prerequisites
- Rust toolchain (`1.85+` recommended for `teloxide 0.17`, `cargo`)
- *(Optional, faster builds on low-RAM machines)* `mold` linker and `sccache`

### Build & Test

```bash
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

# Switch dry-run off only when ready for live Gmail sending
get-hired config set-dry-run false

# Start continuous scheduler + Telegram approval/command bot
get-hired serve --foreground

# Or manage everything interactively via the 6-tab TUI
get-hired tui
```

---

## Roadmap (Build Order)

- [x] **Goal 1 (Days 1–3):** Workspace skeleton, `LlmProvider` + `FauxProvider`, SQLite schema & migrations, profile & evidence-bank ingestion, CLI/TUI foundation, BYO API keys.
- [x] **Goal 2 (Weeks 1–2):** YC, HN, ATS (`Greenhouse`, `Lever`, `Ashby`, `Workable`) & RSS sources, scoring rubric + read-only dossier research, Selection Coach hook, daily Telegram digest, cron scheduler, TUI Opportunities inspector.
- [x] **Goal 3 (Week 3):** Evidence-verified drafting + copy-paste DM drafts, Telegram/CLI/TUI `ApprovalGate` (`Approve` / `Edit` / `Skip` + `/pause`), Gmail OAuth2 sending (daily cap + no repeat contact), thread reply detection, and automatic follow-up tracking.
- [ ] **Goal 4 (Weeks 4–5):** Automated form-filling sidecar for Greenhouse, Lever, and Ashby with screenshot approval and captcha handoff.
- [ ] **Goal 5 (After):** Plugin API freeze and MCP (`rmcp`) tool ecosystem support.
