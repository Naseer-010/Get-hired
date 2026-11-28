# get-hired

An agentic, Rust-native job search and startup outreach harness built around a durable SQLite pipeline, type-safe human approval gates, an evidence-grounded claim bank, and Telegram/TUI control.

> **Current Status — Goal 2 Complete (Weeks 1–2):** Live discovery sources (YC Directory, Hacker News "Who is hiring", Greenhouse, Lever, Ashby, Workable, and RSS feeds), prompt-injection-isolated cheap-model scoring, company dossier research, Selection Coach hook suggestions, `teloxide` Telegram daily digest + `/pause`/`/resume`/`/digest` controls, `tokio-cron-scheduler` runtime, and an upgraded `ratatui` TUI with an Opportunities & Dossier Inspector. **Digest-only mode — no emails or applications are sent automatically.**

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
| `get-hired-store` | SQLite persistence via `sqlx` (13-table schema, WAL mode, FIFO stage queries, repos for `opportunities`, `dossiers`, `contacts`, `pipeline_state`, `evidence`, `user_profile`, `audit_log`, `answer_bank`, `daily_stats`) | Implemented |
| `get-hired-sources` | YC Directory (`yc-oss` JSON API), HN Algolia ("Who is hiring"), Greenhouse, Lever, Ashby, Workable, Funding RSS (`feed-rs`), and `FauxSource` | Implemented |
| `get-hired-outreach` | Prompt-injection-delimited `OpportunityScorer`, read-only `DossierResearcher`, and `SelectionCoachHook` ("improve my selection chances") | Implemented (Goal 2) |
| `get-hired-channels` | Telegram (`teloxide`) channel with HTML digest formatter, inline keyboards, chat-ID authorization, `/pause`/`/resume`/`/status`/`/digest`, and `MockChannel` | Implemented |
| `get-hired-pipeline` | Durable state machine (`Discover -> Dedupe -> Score -> Research -> Digest`), exponential retry backoff, `/pause` kill switch, and `tokio-cron-scheduler` jobs | Implemented (Goal 2) |
| `get-hired-cli` | `clap` CLI binary (`get-hired`), `figment` layered TOML/env config, profile/evidence ingestion, BYO API keys, `sources`, `run`, `serve`, `telegram`, `export`, and `ratatui` TUI | Implemented |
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
# Cheap model for scoring & dossier synthesis + strong model for future drafting
get-hired llm set-key openrouter sk-or-... --role scoring --model openai/gpt-4o-mini
get-hired llm set-key anthropic sk-ant-... --role drafting --model claude-sonnet-4-20250514

# Or local Ollama without an API key
get-hired llm set-key ollama "" --role scoring --model llama3.1

get-hired llm test
```

### 3. Configure Discovery Sources (YC, HN, ATS, RSS)

```bash
get-hired sources list
get-hired sources add yc-batch W25
get-hired sources add greenhouse stripe
get-hired sources add lever <company-slug>
get-hired sources add ashby <board-slug>
get-hired sources add workable <account-slug>
get-hired sources add rss https://news.ycombinator.com/rss

# Preview live items from any source without touching the DB
get-hired sources test yc --limit 5
get-hired sources test hn --limit 5
get-hired sources test greenhouse --limit 5
```

### 4. Connect Telegram & Run the Pipeline / Server

```bash
# Configure Telegram bot token & authorized chat ID (message /start to discover your ID)
get-hired telegram setup <BOT_TOKEN> --chat-id <CHAT_ID>
get-hired telegram test --send-sample

# Run one discovery -> score -> dossier -> digest pass (offline faux or live)
get-hired run --faux --send-digest
get-hired run --send-digest

# Preview or re-send the daily digest from SQLite
get-hired telegram digest --preview
get-hired telegram digest

# Start the continuous cron scheduler + Telegram long-polling server
get-hired serve --foreground

# Launch the interactive ratatui TUI dashboard
get-hired tui
```

### Other Useful Commands

```bash
get-hired status
get-hired audit --limit 20
get-hired export opportunities --format csv -o opportunities.csv
get-hired export evidence --format csv -o evidence.csv
get-hired export all --format json
get-hired config show   # prints config with secrets masked
```

---

## Roadmap (Build Order)

- [x] **Goal 1 (Days 1–3):** Workspace skeleton, `LlmProvider` + `FauxProvider`, SQLite schema & migrations, profile & evidence-bank ingestion, CLI/TUI foundation, BYO API keys.
- [x] **Goal 2 (Weeks 1–2):** YC, HN, ATS (`Greenhouse`, `Lever`, `Ashby`, `Workable`) & RSS sources, scoring rubric + read-only dossier research, Selection Coach hook, daily Telegram digest (no sending), cron scheduler, TUI Opportunities inspector.
- [ ] **Goal 3 (Week 3):** Evidence-verified drafting, Telegram inline approval gate (`Approve` / `Edit` / `Skip` + `/pause`), Gmail OAuth sending, reply & follow-up tracking.
- [ ] **Goal 4 (Weeks 4–5):** Automated form-filling sidecar for Greenhouse, Lever, and Ashby with screenshot approval and captcha handoff.
- [ ] **Goal 5 (After):** Plugin API freeze and MCP (`rmcp`) tool ecosystem support.
