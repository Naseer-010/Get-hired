# Get Hired

[![npm](https://img.shields.io/npm/v/get-hired)](https://www.npmjs.com/package/get-hired)
[![Verify](https://github.com/Naseer-010/Get-hired/actions/workflows/ci.yml/badge.svg)](https://github.com/Naseer-010/Get-hired/actions/workflows/ci.yml)
[![Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[GitHub Releases](https://github.com/Naseer-010/Get-hired/releases)

Get Hired is a self-hosted job search agent. It checks your sources on a schedule, ranks openings against your experience and prepares outreach or supported applications for review. You approve each email and application before the agent delivers it.

The Rust application keeps your profile, evidence, drafts and delivery history in a local SQLite workspace. Run it in your terminal or as a supervised service. Choose Ollama or a hosted model API, and connect Telegram if you want to review work from your phone.

[Quick start](#quick-start) · [Live setup](#set-up-your-own-agent) · [Continuous operation](#run-continuously) · [Command reference](#command-reference) · [Contributing](#contributing)

## Quick start

### Install

Use Node.js 20 or newer with npm on **Windows x64** or **Linux x64**. On Linux, the native binary needs glibc and OpenSSL 3. The npm release includes the native executable.

```sh
npm install -g get-hired@0.1.2
get-hired --version
get-hired
```

Use the explicit `0.1.2` version for both platforms. The npm default tag currently points to `0.1.1`, which requests a missing Windows binary package. Version `0.1.2` uses the published scoped binaries. If npm skips optional dependencies, reinstall with `npm install -g --include=optional get-hired@0.1.2`. On Windows, run `where.exe get-hired` to check which install is on your PATH. If PowerShell blocks the script shim, try `get-hired.cmd --version`.

[View on npm](https://www.npmjs.com/package/get-hired) · [Native packages and source launchers](docs/distribution.md) · [Windows guide](docs/windows.md) · [Linux guide](docs/linux.md)

### Try the offline demo

At first launch, use the arrow keys and Enter to choose **Offline demo**. It uses sample data and simulated actions, so you can explore without an API key or your résumé. In the Get Hired console, run `/search` and open `/dashboard` to see the shortlist. Press Esc to return to chat and type `/help` for available commands.

For a repeatable CLI demo, use an isolated workspace. The `init` command writes its sample profile to the path below.

```sh
get-hired init demo-workspace
get-hired --config demo-workspace/config.toml profile ingest demo-workspace/data/profile.json --faux --no-embed
get-hired --config demo-workspace/config.toml --dry-run run --faux
get-hired --config demo-workspace/config.toml dashboard --faux
```

`--faux` selects offline adapters for the command. `--dry-run` blocks outreach email delivery and application submission. A dry run with live integrations can still visit job sites, call model APIs and fill browser forms.

## What the agent does

| Workflow | What you can expect |
| --- | --- |
| Find and rank roles | Choose Hacker News hiring posts, Y Combinator, public company boards, RSS or Atom feeds, or optional Remotive listings. The agent deduplicates openings and records match reasons. |
| Build evidence | Import a factual profile or choose résumé files and authorized GitHub repositories to watch. Observations keep their sources. Inspect the evidence before relying on it. |
| Prepare outreach | Review the observed recipient, the draft and its supporting claims. Editing the draft requires a fresh approval. Gmail delivers approved emails in live mode. |
| Prepare applications | With the browser bridge enabled, fill supported Greenhouse, Lever and Ashby forms. Unknown required answers stop preparation. Review the filled form and screenshot before approving submission. |
| Track replies and follow-ups | Gmail reply tracking cancels planned follow-ups when someone replies. Each follow-up goes through its own review. Social messages use a manual handoff. |

A single role can have an outreach draft and an application with independent review states. Local matching preferences can learn from your feedback and outcomes. Inspect them with `get-hired feedback` or turn off learning in the monitoring settings.

## Set up your own agent

Run `get-hired setup` or open `/setup` in the console. The wizard guides you through models, profile, sources, schedules, safety limits and integrations. Save the profile and try a bounded dry run before enabling delivery.

1. **Choose a model provider.** Use Ollama, OpenAI, Anthropic, Gemini, OpenRouter or an OpenAI-compatible endpoint. You can choose separate scoring, drafting and embedding models. Hosted APIs may charge for usage. Test your settings with `get-hired doctor --probe-models`.
2. **Add your experience.** Use the guided form, import a résumé or start with a JSON profile from `get-hired profile template -o profile.json`. Ingest it with `get-hired profile ingest profile.json --no-embed`, then check it with `get-hired profile show` and `get-hired profile evidence`.
3. **Choose sources and a schedule.** Enable relevant boards or add feeds in setup. For example, `get-hired sources add greenhouse COMPANY_BOARD_SLUG` registers a public Greenhouse board. Run `get-hired sources list` to review your choices.
4. **Connect integrations as needed.** Use `/connect` for Gmail delivery and tracking or for Telegram review cards and digests. The browser bridge and Chromium are separate setup steps for application preparation.

JSON and TOML profiles parse locally. Résumé text can be sent to your drafting model for parsing. PDF import needs Poppler's `pdftotext` and a text layer. DOCX import needs Python 3. `--no-embed` allows keyword evidence search without generating embeddings. If you use browser applications, set the profile's `resume_path` to the absolute file to upload.

[Interactive setup guide](docs/interactive-cli.md) · [Gmail linking](docs/interactive-cli.md#gmail-linking) · [Telegram linking](docs/interactive-cli.md#telegram-linking) · [Browser bridge setup](docs/distribution.md#install-a-local-build)

### Run and review a dry pass

```sh
get-hired doctor
get-hired --dry-run run --limit 10
get-hired drafts list
get-hired apply list
```

Use `get-hired drafts show DRAFT_ID` to check the recipient, wording and evidence. Use `get-hired apply show APPLICATION_ID` to inspect an application and locate its review artifacts. For live delivery, configure the relevant integration and deliberately switch modes with `get-hired config set-dry-run false` once you are ready. `get-hired drafts approve DRAFT_ID` or `get-hired apply approve APPLICATION_ID` can take the corresponding external action in live mode. Every approval binds to the draft revision or application session you reviewed.

If a site asks for a required answer the agent lacks, add the truthful answer to your answer bank or complete the form yourself. CAPTCHAs and unsupported controls may require manual completion. Use the operations guide for changed forms, uncertain deliveries and manual receipts.

[Review and delivery recovery](docs/operations.md#review-and-delivery-recovery) · [Supported integrations and verification](docs/verification.md)

<details>
<summary>Configure a workflow from the command line</summary>

Choose job boards and confirm a source works before adding it to your schedule.

```sh
get-hired sources toggle yc true
get-hired sources toggle hn true
get-hired sources add rss https://example.com/jobs.rss
get-hired sources add keyword rust
get-hired sources test hn --limit 5
```

Use `get-hired config path` to locate your configuration and `get-hired llm show` to inspect the model roles. Each role has its own provider, model, endpoint, context and output budget. Set the context window to a capacity your server supports. Configure credentials with the setup wizard or environment variables such as `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY` and `OPENROUTER_API_KEY`. Keep credentials out of source control.

Use `get-hired monitor` to poll configured résumé and GitHub sources once. `get-hired profile history` shows snapshots and `get-hired suggestions` lists suggestions triggered by new evidence. Preserve the profile ID when changing your email. Keep one canonical watched résumé per profile and use absolute paths in TOML.

```sh
get-hired feedback
get-hired feedback OPPORTUNITY_ID prefer
get-hired feedback OPPORTUNITY_ID interviewed
```

For a recurring application question, save a factual answer for review.

```sh
get-hired answers add "work authorization" "YOUR_TRUTHFUL_ANSWER" --sensitive
get-hired answers match "Are you authorized to work here?"
```

[Example configuration](config.example.toml) · [Model setup](docs/interactive-cli.md#settings-and-models) · [Evidence and learning](docs/architecture.md#observation-and-memory)

</details>

## Run continuously

In chat, choose **True** under `/remote` to keep the worker running after you close chat. Keep the host awake and connected. For supervised deployments, run one service per database.

```sh
get-hired serve --foreground
```

Use `/pause` and `/continue` in chat to control background work. The pause preference, approvals, receipts and checkpoints survive restart. Telegram uses `/resume` to continue. In the terminal console, `/resume PATH` imports a résumé.

Default schedules use six-field cron expressions in UTC, with seconds first.

| Job | Default |
| --- | --- |
| Discovery and preparation | Every six hours |
| Reply checks and due follow-ups | Hourly |
| Digest | 09:00 UTC daily |

Configuration precedence runs from built-in defaults to TOML, environment variables, then explicit CLI flags. Use `get-hired config path` to find the active file. Set `GET_HIRED_CONFIG` or pass `--config` for a separate workspace. Nested overrides use `GET_HIRED__SECTION__KEY`. A running service reloads valid file changes and keeps its last working configuration on validation failure. Storage paths and startup environment changes require a controlled restart.

[Linux user service](docs/operations.md#linux-user-service) · [Windows Scheduled Task](docs/windows.md#continuous-operation) · [Containers](docs/operations.md#containers) · [Backup and upgrade](docs/operations.md#backups-and-upgrades)

## Privacy and approvals

- The local workspace contains your profile, evidence, review artifacts and history. Config files may include provider credentials, OAuth tokens or Telegram tokens. Protect these files and take care when sharing exports.
- Live discovery contacts job sources. Hosted model requests can include résumé, research and project text. Choose a reachable local model endpoint if you want to keep inference on your own infrastructure.
- Application preparation can upload your résumé before submission approval. Connected Telegram chats can receive review cards and screenshots. Private GitHub monitoring requires explicit opt-in and a token with access to the chosen repositories.
- Approval is specific to the version you review. The agent verifies candidate claims and stops when required answers are missing. Use the audit log and reconciliation commands when delivery is uncertain.

[Architecture and approval flow](docs/architecture.md#durable-state-and-workflow) · [Approval and recovery invariants](CONTRIBUTING.md#approval-and-recovery-invariants)

## Command reference

Run `get-hired COMMAND --help` for the exact options. In chat, type `/` to open the command picker. List commands show record IDs.

| Task | CLI |
| --- | --- |
| Configure the agent | `get-hired setup`, `get-hired settings`, `get-hired model` |
| Manage profile and sources | `get-hired profile`, `get-hired sources` |
| Run or schedule work | `get-hired run`, `get-hired serve --foreground` |
| Review results | `get-hired dashboard`, `get-hired drafts list`, `get-hired apply list` |
| Inspect decisions and status | `get-hired status`, `get-hired audit`, `get-hired feedback` |
| Diagnose or recover | `get-hired doctor`, `get-hired actions list` |
| Manage integrations | `get-hired gmail`, `get-hired telegram`, `get-hired mcp` |
| Inspect extension manifests | `get-hired plugins` |
| Export local data | `get-hired export all --format json` |

See the [documentation index](docs/README.md) for platform guides and the release checklist. Report vulnerabilities through the [security policy](SECURITY.md).

## Contributing

Fork the project to add a job source, read-only research tool, hook or review channel. Implement the relevant Rust trait, register it in the runtime and rebuild. The RSS adapter is a starting point for sources. Use saved listings to test normalization and deduplication. `get-hired plugins` lists registered sources, hooks and tools.

[Contributor guide](CONTRIBUTING.md) · [Plugin API](crates/plugin-api/src/lib.rs) · [RSS example](crates/sources/src/rss.rs) · [Architecture](docs/architecture.md) · [Issue tracker](https://github.com/Naseer-010/Get-hired/issues)

### Build and verify

Use stable Rust and the checked-in lockfile. For browser fixture tests, install Node.js 20 or newer and Playwright Chromium.

```sh
cargo install --path crates/cli --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo build --locked --bin get-hired
python3 scripts/smoke.py
```

Run the browser fixtures from the sidecar directory.

```sh
cd sidecar/playwright
npm ci
npx playwright install chromium
npm test
```

The smoke test exercises the offline workflow and dry-run approval. Browser tests use local fixtures. Live integrations need your own credentials and deployment checks. See the [verification matrix](docs/verification.md), [packaging guide](docs/distribution.md).

## License

Get Hired source is licensed under [Apache License 2.0](LICENSE). See [NOTICE](NOTICE) for attribution and third-party terms.
