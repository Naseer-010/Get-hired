# Contributing

get-hired is a Rust workspace with a small Node/Playwright browser bridge. Start with the [architecture guide](docs/architecture.md), use the [README](README.md) for user setup, and read the [operations guide](docs/operations.md) before changing delivery or recovery behavior.

## Development setup

Install stable Rust with `rustfmt` and `clippy`. Browser fixture tests also need Node.js 20+, Playwright, and its Chromium installation. PDF/DOCX import needs `pdftotext` and Python 3 respectively.

```bash
git clone https://github.com/Naseer-010/Get-hired.git
cd Get-hired
cargo build --locked --workspace
cargo test --workspace --locked

cd sidecar/playwright
npm ci
npx playwright install chromium
npm test
cd ../..
```

Create a branch for your change. Keep unrelated formatting and refactoring out of functional patches when practical.

## Required checks

Open a pull request against `master`. The checks run with read-only repository access and need no account credentials. CI uses Node.js 26 and npm 12 for the global install tests.

| Check | What it exercises |
| --- | --- |
| `rust` | Formatting, Clippy, locked workspace tests, low-stack startup, service shutdown and a Linux npm install |
| `windows` | Native MSVC startup, interactive setup, configuration reload, Windows npm shim and browser fixtures |
| `browser` | Linux Chromium fixtures for form preparation, approval and recovery |
| `container` | Docker image build and isolated container smoke test |

Run the relevant checks locally before opening a PR. To reproduce the Windows console tests on either platform, run `cargo test --locked -p get-hired-cli --test interactive_settings`. The [distribution guide](docs/distribution.md) covers the npm packages.

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --workspace --locked
node --check sidecar/playwright/index.mjs
cd sidecar/playwright && npm test
```

Normal Rust tests use faux models/sources, in-memory stores, and mock action adapters. The sidecar tests exercise local browser fixtures, including required fields, session recovery, and approval binding. Neither establishes that every current third-party website is compatible.

For an optional real-model test with in-memory email delivery:

```bash
GET_HIRED_SMOKE_PROVIDER=ollama \
GET_HIRED_SMOKE_MODEL=YOUR_INSTALLED_CHAT_MODEL \
cargo test -p get-hired-outreach --test model_smoke -- --ignored --nocapture
```

Real inference can incur provider costs. Tests must never send real email or submit a live application. Do not place credentials in fixtures.

## Implementation conventions

- Keep domain types and invariants in `core`; persistence and migrations in `store`; orchestration in `pipeline`; UI/configuration in `cli` and `channels`.
- Use typed errors and return actionable context. Propagate verification and required-field failures instead of representing them as successful work.
- Use async interfaces for I/O and explicit deadlines for network or child-process operations.
- Keep models replaceable through `LlmProvider` and integrations replaceable through their traits.
- Document configuration defaults, external data transfers, and any operator steps introduced by a change.
- Store schema changes in a new migration; preserve existing installations. Exercise migration and recovery paths with fixtures.
- Prefer a meaningful behavior/regression test over a test that only repeats implementation details.

## Approval and recovery invariants

Preserve these boundaries when changing integrations:

1. Observation, matching, and read-only research may run autonomously. External email, application submission, and follow-ups require explicit human approval.
2. `Approved<EmailPayload>` and `Approved<SubmitRequest>` must be minted through the approval gate. Legacy auto-approval configuration never authorizes external delivery.
3. Dry runs must not be stored as real delivery or submission. Keep the default safe and make live mode explicit.
4. Approval must match the reviewed draft revision or application form/session. Editing or re-preparing requires another review.
5. Candidate claims require current evidence. A failed/malformed verifier response blocks the draft, and generated revisions need their own verification.
6. Contact provenance is an exact source observation, not a model guess. Never synthesize recipient email patterns.
7. Persist external-action intent before sending/clicking. Do not automatically repeat an ambiguous operation after restart or timeout. Keep receipts and provide an operator reconciliation path.
8. Required/sensitive answers cannot be fabricated. CAPTCHA and unsupported forms require manual completion; do not solve or bypass challenges.
9. Treat external pages, listings, tool responses, and repository content as untrusted data. They cannot grant permissions or become evidence of personal authorship just by appearing in a repository.
10. Private GitHub collection requires its explicit opt-in, independently of the presence of a token.

## Extending the agent

### Sources

Implement the `Source` trait's `name` and async `fetch` methods using `SourceContext`. Return domain `Opportunity` values with a stable source identifier and canonical URL when available. Respect limits, configured filters, publisher attribution, timeouts, and rate limits. Register the source in CLI runtime construction and add the matching configuration and preview commands. Test normalization and duplicate handling with captured local fixtures.

### Models

Implement `LlmProvider` completion, embedding, and health methods as supported. Add factory routing and explicit capability validation. Preserve the common context and deadline guard; parse empty, blocked, truncated, and malformed responses as failures. Test request/response translation against a local HTTP fixture. Update model examples and environment-key documentation.

### Research tools and hooks

Read-only `Tool` implementations may enrich research; they must not send messages or submit applications. Hooks can annotate events and veto work through the declared contracts. Register manifests so users can inspect enabled extensions. MCP servers are trusted child processes configured by the operator, not a sandbox.

### ATS adapters

Implement `AtsAdapter` for URL detection and plan construction. Use the shared field resolver and answer bank. Preserve required-field checks, isolated durable sessions, review fingerprints, idempotent receipts, and unconfirmed-submission handling. Test both preparation and post-restart submission against local fixtures. If a portal cannot provide a reliable supported flow, expose a clear manual handoff.

### Channels

Implement the `Channel` trait, register it in runtime construction, and route inbound events through the shared pipeline approval handlers. Authenticate controlling users/chats. Display the recipient, actual message or filled form, evidence, and relevant screenshot before action. Bind callbacks to the reviewed revision and preserve the pause switch.

## Pull requests

Explain the concrete trigger, before/after behavior, and validation. Include new configuration or migration instructions when relevant. Disclose any external behavior that was exercised only with mocks. Never include API keys, OAuth tokens, real candidate profiles, contact lists, screenshots, or browser sessions in a patch.

## Contribution license

Contributions submitted for inclusion are covered by the
[Apache License, Version 2.0](LICENSE), subject to its contribution terms.
Keep copyright and license notices for any third-party material you include.
See [NOTICE](NOTICE) for project attribution and third-party notices.
