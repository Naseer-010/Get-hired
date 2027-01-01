# Get Hired

[![npm](https://img.shields.io/badge/npm-get--hired-CB3837?logo=npm)](https://www.npmjs.com/package/get-hired)
[![Verify](https://github.com/Naseer-010/Get-hired/actions/workflows/ci.yml/badge.svg)](https://github.com/Naseer-010/Get-hired/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-25764b)](LICENSE)

**A self-hosted job search agent for your terminal.** Get Hired checks job boards on a schedule, ranks openings against your résumé, and prepares outreach and applications for review. You can trace a claim in an email back to your experience, edit it, and decide whether to send it. Every email and application needs your approval.

[Install](#install) · [Quick start](#quick-start) · [Model providers](#connect-a-model) · [Dashboard](#dashboard) · [Review and send](#review-and-send) · [Slash commands](#slash-commands) · [Shell commands](#shell-commands) · [Contribute](#contributing)

## Install

Use npm with **Node.js 20+** on **Windows x64** or **Linux x64** (glibc and OpenSSL 3). npm installs the native Rust binary for your system.

```sh
npm i -g get-hired@latest
get-hired --version
```

If npm skipped optional dependencies, reinstall with `npm i -g --include=optional get-hired@latest`. If PowerShell blocks the script shim, try `get-hired.cmd --version`.

You can also download a [standalone Linux or Windows build](https://github.com/Naseer-010/Get-hired/releases/latest) with its SHA-256 checksum, or run the [container image](https://github.com/Naseer-010/Get-hired/pkgs/container/get-hired) on Linux x64.

```sh
docker run --rm ghcr.io/naseer-010/get-hired:latest --version
```

[Windows setup](docs/windows.md) · [Linux setup](docs/linux.md) · [Release packages](docs/distribution.md) · [Changelog](CHANGELOG.md)

## Quick start

For a first search with your own profile, start with the browser integration off. This lets you find jobs and draft emails before installing Chromium. Skip the first line if you already configured browser applications.

```sh
get-hired settings set apply.enabled false
get-hired
```

1. Choose **Start setup**. Select **Local Ollama** or **Hosted API** and [connect a model](#connect-a-model).
2. Import your résumé or enter your experience. Check your skills, target roles and location preferences. For a structured profile, JSON and TOML parse locally. Text, Markdown, PDF and DOCX content goes to your drafting model. PDF needs Poppler’s `pdftotext` and DOCX needs Python 3.
3. Choose a delivery mode. **Dry run** lets you search real listings and simulate delivery. **Live** allows a reviewed approval to send an email or submit a form.

Inside Get Hired, enter these commands one at a time. Press **Esc** to return from the dashboard.

```text
/profile
/setup sources
/search
/dashboard
```

Pick sources such as Hacker News, Y Combinator, Remotive, RSS or a company’s public Greenhouse, Lever, Ashby or Workable board. `/search` discovers and scores roles. Open the dashboard to compare matches. To research companies and prepare drafts too, run `/run` and then `/drafts`.

> **Just exploring?** Choose **Offline demo** during model setup or follow the [isolated demo](#offline-demo). Live providers can charge for inference even in dry-run mode.

## Connect a model

Use `/setup models` in chat or run the following in your shell. You can revisit this section without repeating the rest of setup.

```sh
get-hired setup models
```

Choose a **drafting** model for chat, résumé parsing and writing. Use the same model for **scoring** or select a separate one to rank listings. Finally choose an **embedding** model for evidence search. A chat model ID and an embedding model ID serve different purposes.

| Wizard choice | What to enter |
| --- | --- |
| Local Ollama (`ollama`) | Install and start [Ollama](https://ollama.com/). Accept `http://localhost:11434/v1` for a local server or enter your server URL. Setup can pull missing models. The suggested chat and embedding tags are `qwen2.5:14b-instruct` and `qwen3-embedding:0.6b`. |
| Hosted API → OpenAI (`openai`) | Use `OPENAI_API_KEY` or the hidden key prompt. The wizard suggests `gpt-4o-mini` for chat and `text-embedding-3-small` for embeddings. |
| Hosted API → Anthropic (`anthropic`) | Use `ANTHROPIC_API_KEY` and a Claude model available to your account. Select another provider for embeddings, such as Ollama or OpenAI. |
| Hosted API → Google Gemini (`gemini-native`) | Use `GEMINI_API_KEY`. Select a Gemini chat model and a separate embedding ID. For Google’s OpenAI-compatible interface, select `gemini` instead. |
| Hosted API → OpenRouter (`openrouter`) | Use `OPENROUTER_API_KEY` and the full model ID including the publisher, such as `openai/gpt-4o-mini`. Pick an embedding provider separately. |
| Hosted API → Custom (`openai-compatible`) | Supply the server’s exact model ID, API base ending in `/v1` and its own key when required. The adapter can fall back to `OPENAI_API_KEY`. Check the destination before using it. |
| Offline demo (`faux`) | Simulated models and sample listings. No provider account required. |

Model names above are wizard suggestions. Choose models your account or hardware supports and enter their actual context capacity. For hosted providers, enter credentials in the hidden prompt or set the matching environment variable **before** starting Get Hired. Leave the prompt blank to use the environment when there is no saved key. Avoid putting secrets in chat, command history or a tracked TOML file.

### Verify the connection

```sh
get-hired llm show
get-hired llm test
get-hired doctor --probe-models
```

`llm show` lists assignments. `llm test` reports provider health for all three roles. Inspect any `WARN` or `ERR` lines. After you have saved a profile, `doctor --probe-models` checks the workspace and asks the configured scoring and drafting models for structured JSON. These calls can use provider credits.

To change a model on the same provider, use `/model scoring MODEL_ID` or `get-hired model drafting MODEL_ID`. To switch providers, endpoints or keys, return to `/setup models`.

<details>
<summary>Example setup with OpenAI for writing and scoring</summary>

1. Run `get-hired setup models` and select **Hosted API → OpenAI**.
2. Enter a chat model ID, provide the key using the hidden prompt or environment, and set the context limit.
3. Choose **Yes** to reuse the model for scoring.
4. Select **OpenAI** for embeddings and choose an embedding model. If you use hidden prompts, supply the key for this role too.
5. Check `get-hired llm show`. Run `get-hired llm test` to check connectivity.

To use a local embedding model instead, select **Local Ollama** in step 4. See [model and settings details](docs/interactive-cli.md#settings-and-models) and the [example configuration](config.example.toml).

</details>

## Dashboard

Open `/dashboard` in chat or run `get-hired dashboard` in a terminal. Home shows the next step, the review queue and recent progress. Press **2** to browse recent roles and **m** to switch to your highest-scoring matches. Use **↑/↓** to select a row and **PgUp/PgDn** to read the full description, message or form.

| Key | Action |
| --- | --- |
| **1–7**, **Tab**, **Shift+Tab** | Switch views. Press **/** to find a view by name. |
| **3** | Review drafts with the recipient, role and supporting evidence. Social messages require manual delivery. |
| **4** | Check application answers, screenshot paths and any missing information. |
| **a**, **x**, **c** | Request approval, skip an item or record a CAPTCHA handoff you already submitted yourself. Available actions depend on the item. |
| **y**, **n** or **Esc** | Confirm with **y**. Cancel with **n** or **Esc**. Live approval can send or submit immediately. |
| **r**, **p**, **Esc** | Refresh saved data, pause or resume background work, or leave the dashboard. |

Use a UTF-8 terminal at least 36 columns by 12 rows. An 80 × 24 window leaves more room for previews. For plain text, including pipes and screen readers, use `get-hired status`, `get-hired drafts list` or `get-hired apply list`. See the [dashboard guide](docs/interactive-cli.md#dashboard-review) for review limits, keyboard navigation and recovery.

## Review and send

A match can have both an email draft and a job application. Review each separately. In chat, list the items, then substitute the ID from the list.

| Task | Inspect | Change | Decide |
| --- | --- | --- | --- |
| Email | `/drafts` → `/drafts show ID` | `/drafts edit ID NEW_BODY` or `/drafts regenerate ID` | `/approve draft ID` or `/skip draft ID` |
| Application | `/apply` → `/apply show ID` | Correct missing answers, then `/apply prepare ID` | `/approve application ID` or `/skip application ID` |

**Before approving**, check the recipient and evidence for an email, or the filled fields and screenshot for a form. Review the new version after editing or re-preparing. Use `/status` to confirm the delivery mode. To enable live delivery from the shell, run `get-hired config set-dry-run false` and recheck the mode. An explicit `--dry-run` flag continues to take precedence for that process.

- **Gmail** — Create a Google Desktop OAuth client with Gmail API access. Enter `/connect gmail`, supply the client details and sender address, then complete browser consent. Verify with `get-hired gmail test`. Replies stop scheduled follow-ups. [Gmail guide](docs/interactive-cli.md#gmail-linking)
- **Telegram** — Create a bot with [BotFather](https://t.me/BotFather), use `/connect telegram` and open the private pairing link. Press **Start** and check `/links`. Leave the worker running to receive review cards. [Telegram guide](docs/interactive-cli.md#telegram-linking)
- **Browser forms** — [Install the Playwright bridge and Chromium](docs/distribution.md#optional-dependencies). Set `apply.sidecar_script` to the absolute path of `index.mjs`, set your profile’s `resume_path`, then run `get-hired settings set apply.enabled true`. Greenhouse, Lever, Ashby and Workable forms may need your input. Preparation can upload a résumé before submission approval, even in a dry run.

If delivery is uncertain, check Gmail and `get-hired actions list` before retrying. [Review and delivery recovery](docs/operations.md#review-and-delivery-recovery)

## Run continuously

Choose `/remote true` to keep scheduled work running after you close chat. `/remote false` stops the console-managed worker after the last console closes. The host must stay awake and online. To operate under a service manager, run one service per database.

```sh
get-hired serve --foreground
```

Use `/setup schedule` to change the defaults. Discovery runs every six hours, reply and follow-up checks hourly, and the digest at 09:00 UTC. Cron expressions use six fields with seconds first. `/pause` and `/continue` control background work across restarts.

[Linux user service](docs/operations.md#linux-user-service) · [Windows startup](docs/windows.md#continuous-operation) · [Containers](docs/operations.md#containers) · [Backups](docs/operations.md#backups-and-upgrades)

## Slash commands

Type these **inside Get Hired**. Press **/** or **Ctrl+P** for the picker, **↑/↓** to select, **Tab** to edit, **Enter** to run and **Esc** to dismiss. Items in brackets are optional. Replace uppercase placeholders with your own values.

### Search, review and scheduling

| Command | What it does |
| --- | --- |
| `/search` · `/sources` | Find and rank roles, or inspect your configured sources. |
| `/run [--faux] [--dry-run]` | Run the configured pipeline once. `--faux` selects simulated adapters. `--dry-run` prevents real sends and submissions. |
| `/dashboard` · `/status` | Explore matches, profile and evidence with keys **1–7**, or check queue counts and delivery mode. |
| `/drafts [STATUS]` · `/drafts show ID` | List drafts awaiting review or inspect one email and its sources. |
| `/drafts edit ID BODY` · `/drafts regenerate ID` | Replace the body yourself or generate a replacement from current evidence. |
| `/apply [STATUS]` · `/apply show ID` · `/apply prepare ID` | List forms awaiting review or input, inspect details or prepare a fresh review. |
| `/approve draft ID` · `/approve application ID` | Authorize the specific reviewed item. In live mode this can send or submit immediately. |
| `/skip draft ID` · `/skip application ID` | Decline the item. |
| `/pause` · `/continue` | Suspend or resume background work. |
| `/remote [true\|false]` | Choose whether the worker stays active when you exit chat. |

### Profile, files and memory

| Command | What it does |
| --- | --- |
| `/profile` · `/profile setup` · `/resume PATH` | Read your profile, edit it or import a résumé. Paths may contain spaces. |
| `/github USER_OR_URL` · `/projects list` · `/projects add` | Save your GitHub profile and manage projects and supporting evidence. |
| `/evidence QUERY` | Find claims supporting a skill or project. |
| `/remember NOTE` · `/memory` · `/memory clear` | Save a career preference, read saved notes or delete them for this profile. |
| `/files allow DIRECTORY` · `/files revoke` | Grant or revoke filename search for this session. File contents require a separate confirmation before sharing with the model. |
| `/clear` | Clear the conversation context. Saved profile and career notes remain. |

### Setup, integrations and help

| Command | What it does |
| --- | --- |
| `/setup [SECTION]` | Open setup or jump to `models`, `profile`, `sources`, `schedule`, `safety`, `monitoring`, `gmail`, `telegram` or `all`. |
| `/settings` · `/settings show` · `/settings get [KEY]` · `/settings set KEY VALUE` | Open settings, inspect redacted values or save a typed change. Example — `/settings set safety.daily_email_cap 5`. |
| `/model [ROLE] [MODEL_ID]` · `/models` | Choose an existing provider’s model for `drafting`, `scoring`, `embedding`, `both` or `all`. |
| `/llm` · `/config` | Inspect model assignments or configuration. |
| `/connect [gmail\|telegram]` · `/integrations` · `/link telegram [CHAT_ID]` | Choose an integration or start pairing directly. |
| `/links` · `/unlink gmail` · `/unlink telegram` | Check connections or remove saved credentials locally. Revoke tokens at the provider separately. |
| `/mcp` · `/mcp list` · `/mcp add NAME COMMAND [--arg VALUE]` · `/mcp test [NAME]` · `/mcp remove NAME` | Manage external MCP servers. Only register executables you trust. Use `get-hired mcp serve` from a shell to expose the read-only server. |
| `/export [WHAT]` | Show the shell commands for exporting data. |
| `/help` · `/h` | Print the command reference. |
| `/quit` · `/exit` · `/q` | Leave the console. **Ctrl+C** also exits. |

<details>
<summary>Telegram bot commands</summary>

Use `/start` or `/help` in the bot chat. `/status` checks progress, `/digest` requests a summary, and `/run` starts a pass. Use `/pause` and `/resume` for the worker. In the terminal, `/resume PATH` imports a résumé and `/continue` resumes work.

Use `/edit DRAFT_ID BODY` to revise a draft or `/skip DRAFT_ID` to decline it. **Approve email using the latest review card.** A typed `/approve DRAFT_ID` lacks the required revision token and will be rejected for email. `/cancel` ends a pending edit or question.

</details>

## Shell commands

Run these **in your system terminal**. Prefix each example in the table with `get-hired`. Use `get-hired --help` or `get-hired COMMAND --help` for flags and arguments.

```sh
get-hired sources add keyword rust
get-hired sources test hn --limit 5
get-hired run --stages discover,score --limit 10
get-hired dashboard
```

| Goal | Commands after `get-hired` |
| --- | --- |
| Start a session | `chat` (default), `console`, `tui`, `dashboard`, `init DIRECTORY` |
| Set up a workspace | `setup [SECTION]`, `settings [show\|get\|set]`, `config path`, `config show`, `config generate`, `config set-dry-run true` |
| Configure inference | `model [ROLE] [MODEL_ID]`, `llm show`, `llm test`, `llm set-key --help`, `doctor [--probe-models]` |
| Maintain profile and evidence | `profile template -o profile.json`, `profile ingest FILE [--no-embed]`, `profile show`, `profile history`, `profile evidence --query TERM` |
| Manage boards and feeds | `sources list`, `sources add greenhouse SLUG`, `sources remove keyword WORD`, `sources toggle hn true`, `sources test SOURCE` |
| Control execution | `run [--stages discover,score,research,draft,apply,track,digest] [--limit N]`, `serve --foreground`, `status` |
| Review email and social drafts | `drafts list`, `drafts show ID`, `drafts edit ID BODY`, `drafts regenerate ID`, `drafts approve ID`, `drafts skip ID`, `drafts handoff ID`, `drafts complete ID --receipt NOTE` |
| Manage applications | `apply list`, `apply show ID`, `apply prepare ID`, `apply approve ID`, `apply skip ID`, `apply complete ID --receipt NOTE` |
| Reuse factual answers | `answers list`, `answers add PATTERN ANSWER [--sensitive]`, `answers match QUESTION` |
| Manage accounts | `link telegram`, `unlink SERVICE`, `gmail setup\|auth\|test\|show`, `telegram setup\|test\|digest\|show`. Use the setup wizard for hidden credential prompts. |
| Check changes and outcomes | `monitor`, `suggestions`, `feedback`, `feedback OPPORTUNITY_ID prefer`, `feedback --reset` |
| Inspect integrations | `plugins`, `mcp list\|add\|remove\|test\|serve` |
| Audit or recover | `audit --limit 20`, `actions list`, `actions reconcile --help`, `actions retry --help` |
| Export records | `export all --format json -o export.json` or choose `opportunities`, `drafts`, `applications`, `answers`, `evidence`, `audit` or `profile` |

### Offline demo

This creates a separate workspace with a sample profile. Run the commands from the same directory.

```sh
get-hired init demo-workspace
get-hired --config demo-workspace/config.toml profile ingest demo-workspace/data/profile.json --faux --no-embed
get-hired --config demo-workspace/config.toml --dry-run run --faux
get-hired --config demo-workspace/config.toml dashboard --faux
```

## Storage and privacy

Get Hired keeps your profile, evidence, approvals and delivery history in local SQLite. `get-hired config path` shows the active TOML file. Use `--config PATH` or `GET_HIRED_CONFIG` for a separate workspace. Overrides apply in order from defaults to TOML, environment variables such as `GET_HIRED__SOURCES__HN_ENABLED`, then command flags.

Protect the config, database, screenshots and exports. They can contain credentials or personal information. Live searches contact job sources, hosted models receive request content, and connected Telegram chats can receive review artifacts. Use local inference to keep model requests on your infrastructure. See [configuration and reload](docs/interactive-cli.md#configuration-reload) and [security reporting](SECURITY.md).

## Contributing

A good first contribution is a job board you use. Start with the [RSS adapter](crates/sources/src/rss.rs), give each listing a stable identifier, and test duplicate imports with a saved fixture. Register the source in the [runtime](crates/cli/src/runtime.rs) and rebuild. You can also extend the Rust traits for research tools, hooks and review channels.

[Contributor guide and checks](CONTRIBUTING.md) · [Plugin API](crates/plugin-api/src/lib.rs) · [Architecture](docs/architecture.md) · [All documentation](docs/README.md) · [Issues](https://github.com/Naseer-010/Get-hired/issues)

## License

Get Hired source is licensed under the [Apache License 2.0](LICENSE). See [NOTICE](NOTICE) for attribution and third-party terms.
