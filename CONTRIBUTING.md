# Contributing to `get-hired`

Welcome! Thank you for your interest in contributing to **get-hired**, an agentic, Rust-native job search and startup outreach harness built around a durable SQLite pipeline, type-safe human approval gates (`ApprovalGate` / `Approved<T>`), an evidence-grounded claim bank, automated ATS form-filling, MCP tool bridging, and Telegram/CLI/TUI interfaces.

Whether you are adding a new discovery source, writing a pipeline hook, supporting another ATS platform, improving the TUI, or fixing a bug, this guide covers everything you need to get set up and ship clean, well-tested changes.

> **Safety First:** `get-hired` keeps `dry_run = true` enabled by default, enforces compile-time approval gates (`Approved<EmailPayload>`, `Approved<SubmitRequest>`) before sending outreach or submitting applications, and **never** attempts to solve or bypass CAPTCHAs or anti-bot gates. Contributions must preserve these safeguards.

---

## Table of Contents

1. [Welcome](#contributing-to-get-hired)
2. [Prerequisites](#prerequisites)
3. [Getting Started](#getting-started)
4. [Development Workflow](#development-workflow)
5. [Architecture Overview](#architecture-overview)
6. [Adding a New Source](#adding-a-new-source)
7. [Adding a New Hook](#adding-a-new-hook)
8. [Adding a New Channel](#adding-a-new-channel)
9. [Adding a New ATS Adapter](#adding-a-new-ats-adapter)
10. [Code Style](#code-style)
11. [Testing Guidelines](#testing-guidelines)
12. [Pull Request Process](#pull-request-process)
13. [License](#license)

---

## Prerequisites

Make sure you have the following installed before building and testing locally:

| Requirement | Version | Notes |
| :--- | :--- | :--- |
| **Rust toolchain** | `1.88+` | Required for Rust 2021 edition workspace crates including `rmcp 3.12` and `teloxide 0.17`. Install via [rustup](https://rustup.rs/) with `rustfmt` and `clippy` components. |
| **Node.js & npm** | `20+` | Required for the single-instance Playwright sidecar at `sidecar/playwright/index.mjs` (`playwright ^1.49.0`). |
| **Chrome / Chromium** | Current stable | Required only for live ATS browser form-filling (`PlaywrightSidecar`). Auto-detected at `/usr/bin/google-chrome`, `/usr/bin/chromium`, or `/usr/bin/chromium-browser`, or configured via `apply.chrome_path` / `GET_HIRED_CHROME_PATH`. Not needed for offline tests or `--faux` runs. |
| **SQLite** | Embedded via `sqlx` | `sqlx 0.8` bundles SQLite support (`sqlite` feature). Installing the `sqlite3` CLI is optional and helpful for inspecting local DBs. |
| **`mold` & `sccache`** *(optional)* | Latest | Recommended on lower-RAM or slower machines to speed up incremental workspace builds. |

---

## Getting Started

1. **Clone the repository**

   ```bash
   git clone <your-fork-or-upstream-url>
   cd get-hired
   ```

2. **Build the workspace**

   ```bash
   cargo build --workspace
   ```

3. **Run the offline test suite**

   All unit and integration tests run offline using deterministic fakes (`FauxProvider`, `FauxSource`, `MockBrowserDriver`, `MockChannel`, `MockEmailSender`) and in-memory SQLite databases:

   ```bash
   cargo test --workspace
   ```

4. **Set up the Playwright sidecar** *(optional, for live browser ATS runs)*

   ```bash
   cd sidecar/playwright
   npm install
   npx playwright install chromium
   cd ../..
   node -c sidecar/playwright/index.mjs
   ```

5. **Run a safe offline CLI smoke check**

   ```bash
   cargo run --bin get-hired -- run --faux --send-digest
   ```

   > **Note:** `.gitignore` excludes `config.toml`, `*.db`, `data/`, `screenshots/`, `.env`, and `sidecar/*/node_modules/`. Copy `config.example.toml` when creating local test configurations so you do not commit secrets or local state.

---

## Development Workflow

### Branch Naming

Create branches from `master` using a descriptive prefix:

- `feature/<short-description>` — New sources, hooks, channels, ATS adapters, CLI/TUI features, or pipeline capabilities (e.g., `feature/wellfound-source`)
- `fix/<short-description>` — Bug fixes, race conditions, or edge-case regressions (e.g., `fix/ashby-dropdown-select`)
- `docs/<short-description>` — Documentation, examples, or comment improvements (e.g., `docs/contributing-guide`)

### Common Cargo & Sidecar Commands

Run these checks routinely while developing:

```bash
# Build all 10 workspace crates
cargo build --workspace

# Run all unit and integration tests across the workspace
cargo test --workspace

# Lint all crates, binaries, tests, and examples with warnings denied
cargo clippy --workspace --all-targets -- -D warnings

# Format all crates consistently
cargo fmt --all

# Verify formatting without modifying files (as in CI)
cargo fmt --all -- --check

# Validate Playwright sidecar JavaScript syntax (if modifying sidecar/playwright/)
node -c sidecar/playwright/index.mjs
```

If you are iterating on a single crate, you can scope commands with `-p`:

```bash
cargo test -p get-hired-sources
cargo clippy -p get-hired-apply --all-targets -- -D warnings
```

---

## Architecture Overview

`get-hired` is a Cargo workspace of **10 Rust crates** plus a **Node.js Playwright sidecar**:

```text
get-hired/
├── Cargo.toml              # Workspace manifest (edition 2021)
├── config.example.toml     # Sample TOML configuration
├── sidecar/playwright/     # Single-instance Chromium sidecar (stdio JSON-lines)
│   ├── index.mjs
│   └── package.json
└── crates/
    ├── core/               # Domain types, traits, ApprovalGate, EvidenceBank, UserProfile
    ├── llm/                # LlmProvider trait + OpenAI/Anthropic/Faux adapters
    ├── store/              # SQLite persistence (sqlx, 14 repos/tables, 2 migrations)
    ├── sources/            # Discovery: YC, HN, Greenhouse, Lever, Ashby, Workable, RSS, Faux
    ├── outreach/           # Scorer, Dossier, Drafter, Follow-ups, Gmail OAuth2, Hooks
    ├── apply/              # ATS adapters, PlaywrightSidecar, Answer Bank resolver, Submitter
    ├── channels/           # Telegram bot (teloxide), approval cards, digest formatter, MockChannel
    ├── pipeline/           # Durable state machine, cron scheduler, DatabaseMcpBackend
    ├── plugin-api/         # Frozen plugin API (v0.1.0), PluginRegistry, rmcp client/server
    └── cli/                # clap CLI (`get-hired`), figment config, ratatui TUI, chat REPL
```

### Crate Dependency Graph

```mermaid
flowchart LR
    cli["get-hired-cli (CLI, TUI, Config)"]
    pipeline["get-hired-pipeline (Engine & Scheduler)"]
    plugin_api["get-hired-plugin-api (Frozen Traits & rmcp)"]
    sources["get-hired-sources (YC, HN, ATS, RSS)"]
    outreach["get-hired-outreach (Scorer, Dossier, Drafter, Gmail, Hooks)"]
    apply["get-hired-apply (ATS Adapters, Browser, Answer Bank)"]
    channels["get-hired-channels (Telegram & Digest)"]
    store["get-hired-store (SQLite & sqlx Repos)"]
    llm["get-hired-llm (LlmProvider & FauxProvider)"]
    core["get-hired-core (Domain Types, Traits, ApprovalGate)"]
    sidecar["sidecar/playwright (Node.js Chromium)"]

    cli --> pipeline
    cli --> sources
    cli --> plugin_api
    cli --> outreach
    cli --> apply
    cli --> channels
    cli --> store
    cli --> llm
    cli --> core

    pipeline --> outreach
    pipeline --> apply
    pipeline --> channels
    pipeline --> store
    pipeline --> llm
    pipeline --> plugin_api
    pipeline --> core

    outreach --> llm
    outreach --> core

    apply --> llm
    apply --> store
    apply --> core
    apply -.->|stdio JSON-lines| sidecar

    sources --> core
    channels --> core
    store --> core
    plugin_api --> core
```

*(Note: `get-hired-pipeline` also uses `get-hired-sources` in `[dev-dependencies]` for end-to-end tests.)*

### Crate Responsibilities & Security Boundaries

| Crate | Package Name | Key Responsibilities |
| :--- | :--- | :--- |
| `crates/core` | `get-hired-core` | Core domain structs (`Opportunity`, `Contact`, `Draft`, `Application`, `Dossier`), `ApprovalGate` & `Approved<T>`, `EvidenceBank`, `UserProfile`, `PipelineEvent` / `EventKind`, and the four extension traits (`Source`, `Tool`, `Hook`, `Channel`). |
| `crates/llm` | `get-hired-llm` | `LlmProvider` trait, OpenAI-compatible client, Anthropic Claude client, provider factory, and deterministic `FauxProvider`. |
| `crates/store` | `get-hired-store` | `Database` (`sqlx` SQLite WAL pool + `Database::in_memory()`), migrations (`001_initial.sql`, `002_outreach_tracking.sql`), and repositories (`OpportunityRepo`, `DossierRepo`, `ContactRepo`, `DraftRepo`, `ApplicationRepo`, `SentMessageRepo`, `FollowupRepo`, `PipelineStateRepo`, `EvidenceRepo`, `ProfileRepo`, `AuditRepo`, `AnswerBankRepo`, `DailyStatsRepo`). |
| `crates/sources` | `get-hired-sources` | Implements `Source` for YC Directory, HN Algolia ("Who is hiring"), Greenhouse, Lever, Ashby, Workable, Funding RSS (`feed-rs`), and `FauxSource`. |
| `crates/outreach` | `get-hired-outreach` | `OpportunityScorer`, read-only `DossierResearcher`, evidence-verified `MessageDrafter`, `FollowupGenerator`, `GmailClient` / `MockEmailSender`, `HookRegistry`, and `SelectionCoachHook`. |
| `crates/apply` | `get-hired-apply` | `AtsAdapter` (`GreenhouseAdapter`, `LeverAdapter`, `AshbyAdapter`), `BrowserDriver` (`PlaywrightSidecar`, `MockBrowserDriver`), `resolve_form_fields`, sensitive-question checks, and `submit_application`. |
| `crates/channels` | `get-hired-channels` | `TelegramChannel` (`teloxide`), `MockChannel`, HTML digest formatting, screenshot approval cards, CAPTCHA handoff alerts, and Answer Bank prompts. |
| `crates/pipeline` | `get-hired-pipeline` | Durable state machine (`Discover -> Dedupe -> Score -> Research -> Draft / Apply -> [ApprovalGate] -> Send / Submit -> Track -> Follow-up -> Digest`), retry backoff, `/pause` kill switch, cron scheduler, and `DatabaseMcpBackend`. |
| `crates/plugin-api` | `get-hired-plugin-api` | Frozen plugin contracts (`PLUGIN_API_VERSION = "0.1.0"`, `PLUGIN_PROTOCOL_VERSION = 1`), `PluginRegistry` (`ToolSafety::ReadOnly` vs `ToolSafety::Gated`), and `rmcp` MCP client/server behind the default `mcp` feature. |
| `crates/cli` | `get-hired-cli` | Binary entry point (`get-hired`), `clap` subcommands, `figment` layered TOML/env config, runtime wiring, interactive chat REPL, and 7-tab `ratatui` TUI. |

**Key architectural invariants:**
- `OpportunityScorer` and `DossierResearcher` never receive email-sending or form-submission tools (`ToolSafety::ReadOnly` only).
- `EmailSender::send_email` and `submit_application` require `Approved<T>` tokens minted exclusively by `ApprovalGate`.

---

## Adding a New Source

Discovery sources implement `get_hired_core::traits::Source` and return normalized `Opportunity` structs.

### Step 1: Check `SourceKind` (`crates/core/src/types.rs`)

- For an external or custom integration, use `SourceKind::Custom("my_source".to_string())` so you do not modify the frozen `get-hired-plugin-api` surface unnecessarily.
- If adding a first-party built-in source kind, add the variant to `SourceKind` in `crates/core/src/types.rs` (including `SourceKind::as_str` and `fmt::Display`) and update the string parsers in `crates/store/src/repos/opportunity_repo.rs` (`parse_source_kind`) and `crates/store/src/repos/application_repo.rs`.

### Step 2: Implement the `Source` Trait (`crates/sources/src/`)

Create a new module, e.g. `crates/sources/src/my_source.rs`:

```rust
//! Discovery source for MyJobBoard.

use async_trait::async_trait;
use serde::Deserialize;

use get_hired_core::traits::{Source, SourceContext};
use get_hired_core::types::{Opportunity, SourceKind};

use crate::{build_http_client, html_to_text, matches_filters};

/// Fetches job opportunities from MyJobBoard.
pub struct MySource {
    client: reqwest::Client,
    boards: Vec<String>,
}

impl MySource {
    /// Construct a new [`MySource`] for the given board slugs.
    pub fn new(boards: Vec<String>) -> anyhow::Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            boards,
        })
    }

    /// Parse a single board response into normalized [`Opportunity`] items.
    pub fn parse_json(
        board: &str,
        body: &str,
        ctx: &SourceContext,
    ) -> anyhow::Result<Vec<Opportunity>> {
        #[derive(Deserialize)]
        struct Item {
            id: String,
            title: String,
            url: String,
            description_html: Option<String>,
        }

        let items: Vec<Item> = serde_json::from_str(body)?;
        let mut opps = Vec::new();

        for item in items {
            let description = item.description_html.as_deref().map(html_to_text);
            let hay = format!("{} {}", item.title, description.as_deref().unwrap_or(""));
            if !matches_filters(&hay, &ctx.filters) {
                continue;
            }

            let mut opp = Opportunity::new(
                item.title,
                board,
                SourceKind::Custom("my_source".to_string()),
            );
            // Deterministic source_id enables deduplication in OpportunityRepo
            opp.source_id = Some(format!("mysrc:{}:{}", board, item.id));
            opp.url = Some(item.url);
            opp.description = description;
            opps.push(opp);

            if opps.len() >= ctx.max_results {
                break;
            }
        }

        Ok(opps)
    }
}

#[async_trait]
impl Source for MySource {
    fn name(&self) -> &str {
        "my_source"
    }

    async fn fetch(&self, ctx: &SourceContext) -> anyhow::Result<Vec<Opportunity>> {
        let mut all = Vec::new();
        for board in &self.boards {
            let url = format!("https://example.com/api/{board}/jobs.json");
            let body = self.client.get(&url).send().await?.error_for_status()?.text().await?;
            all.extend(Self::parse_json(board, &body, ctx)?);
            if all.len() >= ctx.max_results {
                all.truncate(ctx.max_results);
                break;
            }
        }
        Ok(all)
    }
}
```

### Step 3: Export from `crates/sources/src/lib.rs`

Register the module and re-export the struct in `crates/sources/src/lib.rs`:

```rust
pub mod my_source;
pub use my_source::MySource;
```

### Step 4: Wire into Config, Runtime, and CLI (`crates/cli/`)

1. **`crates/cli/src/config.rs`**: Add fields to `SourcesConfig` (e.g., `pub my_source_boards: Vec<String>`) with `Default` support, and document them in `config.example.toml`.
2. **`crates/cli/src/runtime.rs`**: Instantiate `MySource` in `build_sources(config, faux)`.
3. **`crates/cli/src/main.rs` & `crates/cli/src/lib.rs`**:
   - Display it in `SourcesAction::List` inside `cmd_sources()`.
   - Add it to `source_vec_mut()` (for `sources add` / `sources remove`) or `SourcesAction::Toggle` if it is a global boolean toggle.
   - Add a match arm in `SourcesAction::Test` so contributors and users can preview it with `get-hired sources test my_source`.

### Step 5: Add Offline Unit Tests

In `crates/sources/src/my_source.rs`, add `#[cfg(test)] mod tests` testing `parse_json` against representative JSON/HTML fixtures and verifying `ctx.filters`, `ctx.max_results`, and `source_id` formatting without making live HTTP calls.

---

## Adding a New Hook

Hooks react synchronously to `PipelineEvent`s emitted during pipeline stages (`OpportunityScored`, `DraftGenerated`, `ApplicationDrafted`, `ApplicationStarted`, etc.) and can continue, annotate, modify, or veto processing.

### Step 1: Implement `Hook` (`crates/outreach/src/hooks.rs`)

`Hook` in `crates/core/src/traits.rs` is **synchronous** (no `#[async_trait]`):

```rust
use get_hired_core::events::{EventKind, PipelineEvent};
use get_hired_core::traits::{Hook, HookAction};
use serde_json::json;

/// Example hook that vetoes or annotates opportunities matching custom rules.
pub struct CompanyBlocklistHook {
    blocked_companies: Vec<String>,
}

impl CompanyBlocklistHook {
    /// Create a blocklist hook with lowercase-matched company names.
    pub fn new(blocked_companies: Vec<String>) -> Self {
        Self { blocked_companies }
    }
}

impl Hook for CompanyBlocklistHook {
    fn on(&self, event: &PipelineEvent) -> HookAction {
        if !matches!(event.kind, EventKind::OpportunityScored) {
            return HookAction::Continue;
        }

        let company = event
            .data
            .as_ref()
            .and_then(|d| d.get("company"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();

        if self.blocked_companies.iter().any(|b| company == b.to_lowercase()) {
            return HookAction::Veto(format!("Company '{}' is on blocklist", company));
        }

        HookAction::Annotate(json!({ "blocklist_checked": true }))
    }
}
```

Available `HookAction` variants (`crates/core/src/traits.rs`):
- `HookAction::Continue` — No changes.
- `HookAction::Annotate(Value)` — Attach JSON metadata (e.g., `suggestions` surfaced by `SelectionCoachHook`).
- `HookAction::Modify(Value)` — Supply modified event payload data.
- `HookAction::Veto(String)` — Cancel the current pipeline step with a reason.

### Step 2: Export and Register in `outreach`, `pipeline`, and `cli`

1. Export the hook struct in `crates/outreach/src/lib.rs`.
2. Register it in `HookRegistry` via `Pipeline::default_hooks` (`crates/pipeline/src/engine.rs`) using `reg.register(Box::new(...))` (or pass a custom `HookRegistry` to `Pipeline::new`).
3. Register its metadata in `build_static_registry()` (`crates/cli/src/runtime.rs`) with `reg.register_hook(Arc::new(...), "hook_name", "Description")` so `get-hired plugins` surfaces it.

### Step 3: Test with `HookRegistry`

Write unit tests in `crates/outreach/src/hooks.rs` constructing `PipelineEvent::new(EventKind::OpportunityScored).with_data(...)` and asserting `HookRegistry::dispatch(&event)` returns the expected annotations or `Err(reason)` on veto.

---

## Adding a New Channel

Channels deliver outbound notifications (digests, approval requests, CAPTCHA alerts, status updates) and stream inbound operator commands (`Approve`, `Edit`, `Skip`, `Pause`, `Resume`, `Command`, `Text`).

### Step 1: Implement `Channel` (`crates/channels/src/`)

Create a new module under `crates/channels/src/` implementing `get_hired_core::traits::Channel` with `#[async_trait]`:

```rust
use std::pin::Pin;

use async_trait::async_trait;
use tokio::sync::broadcast;
use tokio_stream::Stream;

use get_hired_core::traits::{Channel, Inbound, Outbound};

/// Custom notification and approval channel.
pub struct MyChannel {
    tx: broadcast::Sender<Inbound>,
}

impl MyChannel {
    /// Construct a new channel instance.
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(64);
        Self { tx }
    }
}

impl Default for MyChannel {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Channel for MyChannel {
    async fn send(&self, message: Outbound) -> anyhow::Result<()> {
        // Handle message.kind (Digest, ApprovalRequest, CaptchaAlert, StatusUpdate, Error),
        // message.text, message.buttons, and message.metadata (e.g., screenshot_path).
        let _ = message;
        Ok(())
    }

    fn events(&self) -> Pin<Box<dyn Stream<Item = Inbound> + Send>> {
        let rx = self.tx.subscribe();
        Box::pin(futures::stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(item) => return Some((item, rx)),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }))
    }
}
```

Important channel requirements:
- **Enforce authorization** on inbound commands/callbacks (just as `TelegramChannel` validates `chat_id`) so unauthorized users cannot trigger `Approve`, `Pause`, or Answer Bank writes.
- **Handle `metadata` fields** used by the pipeline, such as `screenshot_path` for pre-submit ATS screenshots and `pending_question_app_id` / `question_pattern` for Answer Bank prompts.
- Reuse formatting helpers in `crates/channels/src/digest.rs` and `crates/channels/src/approval_card.rs` where possible.

### Step 2: Export and Wire into Runtime (`crates/channels/` & `crates/cli/`)

1. Export the module and struct in `crates/channels/src/lib.rs`.
2. Add configuration fields to `AppConfig` (`crates/cli/src/config.rs`) and `config.example.toml`.
3. Wire channel instantiation in `crates/cli/src/runtime.rs` (`build_pipeline`, `build_static_registry` using `PluginKind::Channel`) and spawn its inbound listener loop in `cmd_serve` (`crates/cli/src/main.rs`), forwarding `Inbound` events to `pipeline.handle_inbound(ev)`.

### Step 3: Verify Offline

Use `MockChannel` (`crates/channels/src/mock.rs`) as a reference for testing outbound message formatting and inbound `Approve`/`Skip`/`Pause` event streams without hitting external APIs.

---

## Adding a New ATS Adapter

ATS adapters translate a scraped `PageSnapshot` into a `FillPlan` (actions, form summary, submit selector, and any `MissingQuestion`s for the Answer Bank) inside `crates/apply`.

### Step 1: Implement `AtsAdapter` (`crates/apply/src/adapters.rs`)

Add your adapter struct and implement `AtsAdapter`:

```rust
/// Workable job-board application adapter.
pub struct WorkableAdapter;

#[async_trait::async_trait]
impl AtsAdapter for WorkableAdapter {
    fn platform(&self) -> SourceKind {
        SourceKind::Workable
    }

    fn matches_url(&self, url: &str) -> bool {
        url.to_lowercase().contains("workable.com")
    }

    async fn prepare_fill_plan(
        &self,
        snapshot: &PageSnapshot,
        profile: &UserProfile,
        saved_answers: &[AnswerBankRow],
        dossier: Option<&Dossier>,
        opp: &Opportunity,
        llm: &dyn LlmProvider,
    ) -> anyhow::Result<FillPlan> {
        build_standard_plan(
            AdapterTarget {
                platform: SourceKind::Workable,
                default_submit: "button[type=\"submit\"]",
            },
            snapshot,
            profile,
            saved_answers,
            dossier,
            opp,
            llm,
        )
        .await
    }
}
```

Reusing `build_standard_plan` (backed by `resolve_form_fields` in `crates/apply/src/questions.rs`) ensures consistent handling of:
- Standard profile fields (name, email, LinkedIn, GitHub, resume upload)
- Answer Bank exact/fuzzy matches
- Sensitive-question detection (`is_sensitive_question`) so personal/demographic/compensation/visa questions pause and prompt the user once rather than letting the LLM guess.

### Step 2: Register the Adapter (`crates/apply/`)

1. In `crates/apply/src/adapters.rs`:
   - Add `Box::new(MyAtsAdapter)` and a `SourceKind` match arm in `select_adapter()`.
   - Update `apply_form_url()` if the ATS separates the job description URL from the application form URL (e.g., appending `/apply` or `/application`).
2. Re-export the adapter in `crates/apply/src/lib.rs`.
3. Update `crates/store/src/repos/application_repo.rs` if you introduced a new `SourceKind` string mapping.

### Step 3: Sidecar & CAPTCHA Rules

- `sidecar/playwright/index.mjs` already performs generic DOM input/select/textarea/file inspection, form filling, full-page screenshots, and passive CAPTCHA detection. Only modify `index.mjs` if a platform uses custom widgets that standard DOM queries miss, and verify with `node -c sidecar/playwright/index.mjs`.
- **Never** implement CAPTCHA solving, evasion, or anti-bot bypasses. Any CAPTCHA must set `captcha_detected: true` so the pipeline pauses and sends a `CaptchaAlert` for manual completion.

### Step 4: Test with `MockBrowserDriver`

Add tests in `crates/apply/src/adapters.rs` using `MockBrowserDriver` and `FauxProvider` to assert `select_adapter`, `apply_form_url`, generated `FillAction`s, and `submit_selector`.

---

## Code Style

All Rust code in this workspace follows these conventions:

- **Rust Edition & Formatting:** Rust `2021` edition, 4-space indentation, standard `rustfmt` layout (`cargo fmt --all`).
- **Naming:** `snake_case` for functions, methods, variables, modules, and files; `UpperCamelCase` for types, structs, enums, and traits; `SCREAMING_SNAKE_CASE` for constants (`PLUGIN_API_VERSION`, `DEFAULT_YC_HIRING_URL`).
- **Lints:** Zero warnings under `cargo clippy --workspace --all-targets -- -D warnings`. Avoid adding `#[allow(...)]` unless clearly justified (such as `#[allow(clippy::too_many_arguments)]` where appropriate).
- **Error Handling:**
  - Use `thiserror` (`#[derive(Error, Debug)]`) for typed library/domain error enums (see `CoreError` in `crates/core/src/error.rs` and `StoreError` in `crates/store/src/error.rs`).
  - Use `anyhow::Result` and `anyhow::bail!` in `crates/cli`, pipeline orchestration, and extension trait signatures (`Source`, `Tool`, `Channel`, `LlmProvider`, `EmailSender`, `BrowserDriver`, `AtsAdapter`).
- **Async Traits:** Use `#[async_trait]` (`async_trait::async_trait`) for async trait definitions and implementations. Keep synchronous traits like `Hook` synchronous.
- **Documentation:** Document all public modules (`//!`), traits, structs, enums, fields/variants where non-obvious, and public functions/methods (`///`). Preserve existing comments and docstrings unrelated to your changes.
- **Frozen Plugin Contract:** `crates/plugin-api` freezes `Source`, `Tool`, `Hook`, `Channel`, and core domain types at `PLUGIN_API_VERSION = "0.1.0"` (`PLUGIN_PROTOCOL_VERSION = 1`). Avoid breaking changes to these contracts.

---

## Testing Guidelines

Every PR must pass `cargo test --workspace` completely offline without network access, real API keys, or a live browser.

### Unit Tests in Each Crate

Place unit tests in `#[cfg(test)] mod tests` at the bottom of the relevant module. Use the workspace's built-in deterministic mocks and fakes:

| Component | Test Double | Crate / Module | Usage |
| :--- | :--- | :--- | :--- |
| LLM calls | `FauxProvider` | `get_hired_llm::faux` | Call `queue_response(...)` / `queue_responses(...)`, inspect `get_requests()`, or simulate errors with `set_error(true)`. |
| Job sources | `FauxSource` | `get_hired_sources::faux` | Use `FauxSource::new()` for default YC/HN/Greenhouse items or `FauxSource::with_items(...)` for custom fixtures. |
| Browser automation | `MockBrowserDriver` | `get_hired_apply::browser` | Queue snapshots via `queue_snapshot(...)`, generate presets via `default_snapshot_for_url(...)`, toggle CAPTCHAs via `set_captcha_on_fill(true)`, and assert `recorded_fills()` / `submitted_selectors()`. |
| Channels | `MockChannel` | `get_hired_channels::mock` | Assert outbound messages with `sent_messages()` and inject simulated operator actions via `push_inbound(...)`. |
| Email delivery | `MockEmailSender` | `get_hired_outreach::gmail` | Assert sent payloads with `sent_emails()` and test reply tracking with `simulate_reply(thread_id, snippet)`. |

### Integration Tests with Temporary SQLite Databases

- **In-memory SQLite (preferred):** Call `Database::in_memory().await` (`crates/store/src/db.rs`), which creates an isolated `:memory:` SQLite connection pool and automatically executes `migrations/001_initial.sql` and `migrations/002_outreach_tracking.sql`.
- **File-backed temporary tests:** When testing file persistence (such as `AppConfig::save`/`load` in `crates/cli/src/config.rs` or on-disk SQLite WAL behavior), create an isolated directory under `std::env::temp_dir()` keyed by `uuid::Uuid::new_v4()` and clean it up before the test exits.
- **Sidecar checks:** If you edit `sidecar/playwright/index.mjs`, verify syntax with `node -c sidecar/playwright/index.mjs` and ensure `MockBrowserDriver` tests remain aligned with the JSON-lines protocol.

---

## Pull Request Process

1. **Fork & Branch:** Fork the repository and create a branch from `master` (`feature/...`, `fix/...`, or `docs/...`).
2. **Keep Changes Focused:** Keep diffs cohesive and preserve unrelated comments, docstrings, and behavior.
3. **Commit Messages:** Write clear, imperative commit messages summarizing *what* changed and *why* (e.g., `feat(sources): add FooBar ATS discovery source`, `fix(apply): preserve existing resume path on Lever`).
4. **Verify Locally Before Opening a PR:**
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `node -c sidecar/playwright/index.mjs` *(if `sidecar/playwright/` was modified)*
   - Ensure no secrets, `config.toml`, `.env`, `screenshots/`, or `*.db` files are staged.
5. **PR Description Template:**

   ```markdown
   ## Summary
   - Brief bullet points describing the change and motivation.

   ## Affected Crates
   - e.g., `get-hired-sources`, `get-hired-cli`

   ## Testing
   - [ ] `cargo fmt --all -- --check`
   - [ ] `cargo clippy --workspace --all-targets -- -D warnings`
   - [ ] `cargo test --workspace`
   - [ ] Added unit/integration tests covering new behavior (offline fakes / `Database::in_memory()`)

   ## Safety & Boundaries
   - [ ] Preserves `dry_run = true` default and `ApprovalGate` / `Approved<T>` checks
   - [ ] No CAPTCHA bypass or anti-bot evasion added
   - [ ] No secrets, tokens, or local databases committed
   ```

---

## License

Contributions to `get-hired` are expected to be licensed under the **MIT License**. *(Note: Check with the repository maintainers or check the repository root if a `LICENSE` file or `[workspace.package] license` field has not yet been committed.)*
