# get-hired

An agentic, Rust-native job search and startup outreach harness built around a durable SQLite pipeline, type-safe human approval gates, an evidence-grounded claim bank, and Telegram/TUI control.

> **Current Status — Goal 1 Complete (Days 1–3):** Workspace skeleton, domain types & `ApprovalGate`, LLM abstraction (`openai`, `openrouter`, `gemini`, `ollama`, `anthropic`, and deterministic `faux` provider), SQLite schema + migrations + repositories, profile & evidence-bank ingestion (JSON / TOML / Markdown + embeddings), BYO API key CLI config, and interactive `ratatui` TUI dashboard.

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
| `get-hired-llm` | `LlmProvider` trait, OpenAI-compatible adapter (OpenAI, OpenRouter, Gemini OpenAI-compat, Ollama), Anthropic Claude adapter, provider factory, and deterministic `FauxProvider` for offline testing | Implemented |
| `get-hired-store` | SQLite persistence via `sqlx` (13-table schema, WAL mode, isolated `:memory:` pool for tests, repos for `opportunities`, `evidence`, `user_profile`, `audit_log`, `answer_bank`, `daily_stats`) | Implemented |
| `get-hired-cli` | `clap` CLI binary (`get-hired`), layered `figment` TOML/env config, profile & evidence ingestion, BYO API key management, Telegram setup/test, JSON/CSV export, and `ratatui` TUI dashboard | Implemented |
| `get-hired-pipeline` | Durable state machine, retries, scheduler, crash-resume | Stub (Goal 2+) |
| `get-hired-sources` | YC Directory, HN Algolia, Greenhouse/Lever/Ashby/Workable, RSS | Stub (Goal 2) |
| `get-hired-outreach` | Dossier, evidence-verified drafting, Gmail OAuth send, follow-ups | Stub (Goal 2–3) |
| `get-hired-apply` | Browser form-filling sidecar (Greenhouse, Lever, Ashby) | Stub (Goal 4) |
| `get-hired-channels` | Telegram (`teloxide`) interactive approval cards & `/pause` | Stub (Goal 2–3) |
| `get-hired-plugin-api` | Public extension traits & MCP (`rmcp`) integration | Stub (Goal 5) |

---

## Quickstart

### Prerequisites
- Rust toolchain (`1.75+`, `cargo`)
- *(Optional, faster builds on low-RAM machines)* `mold` linker and `sccache`

### Build & Test

```bash
cargo test --workspace
cargo build --bin get-hired
```

### Initialize a Workspace

```bash
# Initialize using XDG config/data paths (~/.config/get-hired, ~/.local/share/get-hired)
cargo run --bin get-hired -- init

# Or initialize an isolated local workspace directory
cargo run --bin get-hired -- init ./my-workspace
```

### Bring Your Own API Key (BYO Key)

Keys can be stored in `config.toml` via the CLI or supplied via environment variables (`OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, or `GET_HIRED__<SECTION>__API_KEY`).

```bash
# Configure OpenAI for all roles
get-hired llm set-key openai sk-...

# Or mix cheap scoring + strong drafting models
get-hired llm set-key openrouter sk-or-... --role scoring --model openai/gpt-4o-mini
get-hired llm set-key anthropic sk-ant-... --role drafting --model claude-sonnet-4-20250514

# Or use local Ollama without an API key
get-hired llm set-key ollama "" --role scoring --model llama3.1

# Verify faux provider + configured live providers
get-hired llm test
get-hired llm test --faux   # offline deterministic test
```

### Ingest Your Profile & Build the Evidence Bank

Every outreach claim traces back to an entry in the SQLite-backed `EvidenceBank` to prevent hallucinated claims.

```bash
# Generate a starter profile template
get-hired profile template -o profile.json

# Ingest structured JSON/TOML or raw Markdown/text resume notes
get-hired profile ingest profile.json
get-hired profile ingest resume.md --faux   # test Markdown extraction offline

# Inspect stored profile and searchable evidence facts
get-hired profile show
get-hired profile evidence --query "rust"
```

### Connect Telegram & Launch the TUI

```bash
# Save your @BotFather token and optional chat ID
get-hired telegram setup <BOT_TOKEN> --chat-id <CHAT_ID>

# Verify Bot API connectivity (calls Telegram getMe)
get-hired telegram test

# Launch the interactive ratatui dashboard
get-hired tui
```

### Other Useful Commands

```bash
get-hired status
get-hired audit --limit 20
get-hired export evidence --format csv -o evidence.csv
get-hired export all --format json
get-hired config show   # prints config with secrets masked
```

---

## Roadmap (Build Order)

- [x] **Goal 1 (Days 1–3):** Workspace skeleton, `LlmProvider` + `FauxProvider`, SQLite schema & migrations, profile & evidence-bank ingestion, CLI/TUI foundation, BYO API keys.
- [ ] **Goal 2 (Weeks 1–2):** YC, HN, and ATS (`Greenhouse`, `Lever`, `Ashby`, `Workable`) sources, scoring rubric + dossier research, daily Telegram digest (read-only).
- [ ] **Goal 3 (Week 3):** Evidence-verified drafting, Telegram inline approval gate (`Approve` / `Edit` / `Skip` + `/pause`), Gmail OAuth sending, reply & follow-up tracking.
- [ ] **Goal 4 (Weeks 4–5):** Automated form-filling sidecar for Greenhouse, Lever, and Ashby with screenshot approval and captcha handoff.
- [ ] **Goal 5 (After):** Plugin API freeze and MCP (`rmcp`) tool ecosystem support.
