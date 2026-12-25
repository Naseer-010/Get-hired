# Verification and supported boundaries

The original implementation gaps are covered by concrete workflows and regression checks:

| Area | Implementation | Verification |
|---|---|---|
| Container packaging | Non-root release image, persistent data/config volumes, packaged Playwright, graceful container stop/restart | `scripts/container_smoke.py`; Chromium fixtures run inside the image |
| Dashboard | Best matches, review queues, recipient and form previews, confirmation and CAPTCHA handoffs | Rust rendering and pipeline tests, plus Linux terminal interaction checks in `scripts/smoke.py` |
| Continuous operation | Foreground service, user systemd installer, startup recovery, persistent pause, single-instance lock, worker supervision, SIGTERM handling | `scripts/smoke.py`; systemd unit validation |
| Profile changes | Filesystem events plus polling, PDF/DOCX extraction, transactional profile/evidence/history snapshots, retry-safe resume refresh | CLI ingestion/monitoring tests; store rollback and snapshot tests |
| GitHub understanding | Explicit private opt-in, account/token guard, repository README/languages/files, verified authored commits, historical cursors, ETags/backoff | Monitoring fixture tests; inspect source-linked evidence with `profile evidence` |
| Learning | Bounded company/role/skill/outcome signals, persistent edited examples, inspect/reset, automatic low-score reconsideration | Store learning and rescore regressions; pipeline exclusion/disable checks |
| Suggestions | Evidence/match suggestions, deduplicated storage, durable delivery retries | Store suggestion tests; `suggestions` CLI |
| Discovery | ATS, YC, HN, RSS and Remotive, transactional cross-source identities and source aliases, last-seen records/checkpoints | Source parser fixtures; concurrent/legacy/renamed discovery regressions |
| Independent workflows | Separate opportunity candidate queues for outreach and ATS; readiness and delivery filters before limits | Pipeline workflow tests; store queue/backlog regressions |
| Outreach | Literal recipient provenance, separate evidence verification, revision-bound cards, persistent send intents/receipts, manual social handoff | Outreach verifier/contact tests; stale-card and uncertain-delivery regressions |
| Application recovery | Separate browser contexts, durable session journals, review tokens, required fields, explicit consent, locked submission intents, recognized confirmation receipts | Real Chromium local-fixture suite; pipeline application safety tests |
| Models | Role-specific providers, native Gemini/Anthropic and compatible endpoints, context/output budgets, deadlines, declared capabilities | Model adapter/guard tests; `doctor --probe-models`; optional model/mock-email smoke |
| Configuration | Defaults, file, double-underscore environment, explicit CLI overrides; authoritative runtime policy; atomic protected config writes | Config round-trip tests; isolated CLI smoke |

Run the [contributor checks](../CONTRIBUTING.md) after changing the code. For the offline dashboard check on Linux, build with `cargo build --locked --bin get-hired` and run `python3 scripts/smoke.py`. The test creates a temporary workspace and needs a pseudo-terminal with resize and shutdown signals. CI runs formatting, Clippy, workspace tests, the offline lifecycle smoke test, the Chromium fixture suite, and a non-root container build/runtime check. Live inference tests are explicitly opt-in and do not deliver email.

## What requires deployment credentials

Authenticated Gmail, Telegram, private GitHub, and employer portals require the user's credentials, permissions and live integration checks. Local fixtures exercise the harness and real browser behavior without contacting employers or recipients. They do not establish that every employer form or account configuration works.

GitHub history is constrained by accessible repositories, default-branch author attribution and API availability. Models can make mistakes; inspect evidence and application screenshots. Scanned PDFs need OCR before ingestion. Unsupported form controls, CAPTCHAs and social-platform delivery use explicit manual handoffs. A recorded manual receipt is an operator report, distinct from a browser-confirmed receipt.

A remote service can accept an action immediately before a connection or process fails. The harness records intent and blocks silent retries in that uncertain interval. Inspect Gmail/the ATS and reconcile the action; do not infer success from a click or a timeout. See the operations guide for recovery commands.
