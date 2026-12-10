# Architecture and extension guide

get-hired separates durable orchestration from probabilistic model output. The Rust harness owns configuration, source access, persistence, state transitions, review gates, limits, delivery, and recovery. A model receives a bounded request and returns text or JSON. It has no direct email or browser-submission tool.

```mermaid
flowchart LR
    S[Job sources] --> DB[(SQLite)]
    M[Resume and GitHub observers] --> E[Profile and evidence]
    E --> DB
    DB --> P[Pipeline]
    P --> L[Scoring and drafting models]
    L --> P
    P --> R[Review through CLI / Telegram / TUI]
    R --> G[Human approval gate]
    G --> A[Gmail / reviewed browser session]
    A --> T[Receipts / reply tracking]
    T --> DB
    R --> F[Inspectable feedback memory]
    F --> DB
```

## Workspace

| Crate | Responsibility |
|---|---|
| `core` | Domain types, profile/evidence bank, extension traits, typed approvals. |
| `store` | SQLite migrations and repositories; monitoring checkpoints, history, feedback, action receipts. |
| `llm` | Provider adapters, protocol translation, output/context checks, request deadlines. |
| `sources` | Discovery adapters and deterministic offline fixtures. |
| `outreach` | Scoring, read-only research, contact provenance, grounded drafting, Gmail, follow-ups. |
| `apply` | ATS adapters, field resolution, browser bridge, approved submission. |
| `channels` | Telegram, formatted review cards/digests, mock channels. |
| `pipeline` | Scheduled work, independent outreach/application progress, approval handlers, tracking. |
| `plugin-api` | Versioned extension exports, registry, MCP client/server. |
| `cli` | Command routing, configuration, profile import, observers, diagnostics, chat, dashboard. |

The Node sidecar in `sidecar/playwright` runs Chromium over a JSON-lines stdio protocol. Rust does not make browser assumptions through model text.

## Durable state and workflow

1. Discovery adapters return normalized opportunities. Persistence deduplicates source identifiers, normalized URLs, and normalized company/title/location identity; observation records preserve freshness.
2. Scoring uses current profile evidence, explicit preferences, configured rubric, and bounded learned adjustments. Explicit excluded companies remain excluded.
3. Read-only research fetches pages and optional MCP results. Contact addresses must be literal observations near the named person; exact source URLs and excerpts are stored in contact notes.
4. Drafting cites the current evidence bank. A separate verifier blocks malformed, failed, or unsupported output. Revisions require another verification. Recent human edits supply style examples, never factual evidence.
5. Application preparation maps supported forms, resolves saved answers, rejects missing required answers, and saves review artifacts. Each application has isolated browser/session state and a review token bound to its reviewed form.
6. A human approval mints an `Approved<T>` token. Email and submission entry points accept that typed payload. Legacy automatic approval fields do not authorize delivery.
7. Outbound email intent is stored before sending, followed by the provider receipt. Ambiguous sends require operator reconciliation rather than blind retries. Browser submission requires an observable success confirmation, which is persisted with the application.
8. Reply tracking cancels follow-up work; due follow-ups become new verified drafts requiring their own approval.

Opportunity progress is an overall summary. Draft/application records are the authoritative state of those independent workflows. Dry-run approvals do not become real delivered/submitted records.

## Observation and memory

Resume imports rebuild resume-derived evidence. Monitored refresh preserves the profile identity, explicit preferences, and separately collected GitHub observations, and atomically checkpoints successful updates. Dated profile snapshots make changes inspectable.

GitHub collection is explicitly scoped. Public recent events/repository metadata are the default. Content analysis, authored commit pagination, extra repositories, and private access have separate opt-ins. API pagination and retention bounds are real limits; observers record findings as evidence observations rather than inventing achievements.

Learning stores decisions and outcomes in SQLite. One effective choice per opportunity avoids repeated approval clicks multiplying influence; explicit choices win. Company and shared role/skill adjustments are bounded. Edited text supplies bounded style examples. No training job or model-weight update occurs.

## Model adapters

`LlmProvider` defines completion, embedding, and health-check methods. The factory wraps providers with capability, context, output, and deadline checks. Hosted and remote self-hosted endpoints follow the same orchestration path.

The context estimator deliberately overestimates many tokenizers using UTF-8 bytes, reserves output and protocol overhead, and rejects overflow. It never silently truncates a candidate's evidence to fit. Adapters include OpenAI-compatible chat/embeddings, native Anthropic Messages, and native Gemini Developer API generation/embeddings. Configured models still need to support the selected operation; diagnostics make explicit probe calls.

## Extensions and MCP

Implement `Source`, read-only `Tool`, `Hook`, or `Channel` and register it in `PluginRegistry`. Rust extensions are linked into the application; plugin manifests do not imply arbitrary runtime shared-library loading.

MCP clients launch explicitly configured child processes. Research receives read-only tools only. Tool safety declarations are operator configuration; trust the server and inspect what it does before enabling it. MCP does not provide a sandbox for child-process execution.

`get-hired mcp serve` exposes read-only status, opportunities, evidence, drafts, applications, and answer-bank inspection. It cannot approve deliveries or submit applications.

## Validation

Use deterministic faux/model and mock-action tests for orchestration, explicit fixtures for provider protocols, and local browser fixtures for the sidecar. The ignored real-model smoke test uses real inference and an in-memory email sender only. Tests do not establish compatibility with every current employer portal, model server, or organization policy.
