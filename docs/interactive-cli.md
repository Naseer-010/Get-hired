# Interactive setup and daily use

`get-hired` provides its own terminal interface. The Rust harness manages your profile, discovery, approvals, browser sessions and delivery state; it calls the model provider you select directly. You can use local Ollama models or a hosted model API.

For npm installation, start with the [README](../README.md#install). For service operation, see [operations](operations.md) and the platform instructions linked there.

## First startup

After installing the prerequisites and binary:

```sh
get-hired
```

On first launch, use the arrow keys and Enter to set up your model, profile, and delivery mode. Then ask about your search, résumé, or interview preparation. Chat uses your current queue status to answer progress questions. Type **/** or press **Ctrl+P** to open the command picker. Use **Up** and **Down** to select, **Enter** to run, **Tab** to insert for editing, and **Esc** to dismiss. Outside the picker, the arrow keys recall recent input.

Choose `/setup` for keyboard selection of sections, model providers, and yes/no options. `/model` offers the current model, a suggested model when available, and custom entry. The composer wraps long prompts and **Shift+Enter** adds a line break in terminals that support it. Use `/exit` or **Ctrl+C** to close chat and restore the previous terminal screen.

Ask “Search for jobs that fit my profile” or run `/search`. Chat runs discovery and scoring and shows matching opportunities. Approval commands still control sending and submissions. Open `/dashboard` for opportunities and evidence. Its number keys **1–7** switch views. Press **Esc** to return to chat.

`/profile` shows the stored résumé sections and their bullets. Use `/remember <career note>` to save preferences under the current profile across restarts. `/memory` shows them and `/memory clear` clears those notes. The agent reads your structured profile from SQLite.

Give chat a directory with `/files allow <directory>`, then ask it to find a filename or read a text file. The grant lasts for the chat session. Hidden paths and symbolic links are excluded. Before reading up to 8 KiB of UTF-8 text, chat asks whether to share that exact file with the configured model. Use `/files revoke` to remove the grant.

Use `setup profile` or `/resume` to re-import with your current model. Résumé import keeps role and project details with their sections and stores awards, credentials, leadership, education dates, and grades separately. With Poppler's link extractor available, PDF imports include their embedded repository and credential links.

Use the same explicit configuration path for every command when maintaining a separate installation:

```sh
get-hired --config /absolute/path/config.toml setup
get-hired --config /absolute/path/config.toml chat
```

`GET_HIRED_CONFIG` also selects that file. Setup saves each completed section; an interrupted wizard can be continued with `get-hired setup SECTION`. Press Enter to retain a displayed value, enter `-` to clear optional text or lists, or type `/cancel` at a normal prompt to stop. Closed input returns an error instead of repeatedly prompting.

The full wizard covers:

1. **Models.** Select Ollama, a hosted/API endpoint, or the offline demo. Choose drafting, scoring and embedding configurations.
2. **Profile.** Create a factual profile with guided prompts, import a resume/profile, or retain your existing profile. Work experience, projects, education and career preferences can be entered separately.
3. **Discovery sources.** Enable YC, HN and optional Remotive discovery, then add ATS board slugs, feeds and keywords.
4. **Monitoring.** Select authorized GitHub activity and resume files to watch. Private repository observation is a separate opt-in requiring `GITHUB_TOKEN`.
5. **Schedule.** Set discovery/preparation, reply checks and digest times using six-field, seconds-first cron expressions in UTC.
6. **Safety.** Set dry-run mode, daily caps, matching threshold and follow-up limits. Human approval remains required for emails and application submissions.
7. **Gmail.** Optionally configure a Google Desktop OAuth client through hidden secret entry and authorize in your browser.
8. **Telegram.** Link an approval channel now or leave it for later.

API keys and bot tokens use hidden terminal entry. Enter retains a saved key where the prompt says so. Provider environment variables are also supported; see [the configuration example](../config.example.toml).

### Local models with Ollama

The default local choices are `qwen2.5:14b-instruct` for drafting/scoring, `qwen3-embedding:0.6b` for embeddings, and a 16,384-token chat context. You can enter different installed or downloadable model tags during setup.

Setup checks Ollama's model list, starts an installed local Ollama server if necessary, and streams download progress for missing models. If Ollama is not installed, follow the displayed installation guidance, then rerun:

```sh
get-hired setup models
```

Chat models receive a prepared Ollama alias with the selected context size. Aliases include the source model, role and context identity so a later drafting-model change can retain the previous scoring model. The base weights are reused. Embeddings use their own model tag.

For a remote Ollama server, enter its endpoint during setup; that server must already be running. The harness and model server must both remain available while the agent is working.

### Hosted and custom APIs

The wizard supports `openai`, `openrouter`, `anthropic`, `gemini-native`, `gemini`, and `openai-compatible` providers. `gemini-native` uses Gemini's native API; `gemini` uses its OpenAI-compatible interface. A custom compatible provider requires its API endpoint and model ID.

Scoring and drafting can share a provider/model or use separate configurations. Anthropic does not supply embeddings, so select another embedding provider. Choose the actual context capacity supported by your selected model. Imported unstructured resumes and subsequent model requests are processed by the configured provider.

### Profiles and resume updates

Guided setup stores the profile and evidence together in SQLite and exports a canonical `profile.json` in the configured data directory. Its absolute path is saved in `profile_path`. Use this path for exports and backups. The database keeps the current working state.

Resume import accepts JSON, TOML, Markdown, text, PDF and DOCX. PDF requires `pdftotext` from Poppler; DOCX requires Python 3. Scanned PDFs need text extraction/OCR before import. JSON/TOML parse locally; unstructured text uses the drafting model.

From chat:

```text
/resume /absolute/path/to/My Resume.pdf
```

Use the complete path; chat accepts spaces in it. Same-user resume updates preserve the profile ID and existing upload path when no new upload is provided. Existing preferences, rubric and safety policy are retained when the imported file omits them; structured JSON/TOML can explicitly provide those fields. Independent GitHub observations remain available.

## Settings and models

Open the section picker:

```sh
get-hired settings
```

The same controls are available from chat:

| Chat command | Purpose |
|---|---|
| `/setup` | Choose a setup section |
| `/setup models` | Configure providers, endpoints, model IDs and context |
| `/setup profile` | Guided profile/import and career goals |
| `/setup sources` | Discovery sources and filters |
| `/setup schedule` | Scheduled work and digest times |
| `/setup safety` | Dry-run, matching threshold and delivery caps |
| `/connect` | Choose Gmail or Telegram |
| `/remote` | Choose whether the local worker stays on after closing chat |
| `/setup monitoring` | Authorized GitHub/resume observers |
| `/settings` | Choose a settings section |
| `/settings get` | Show resolved settings with credentials redacted |
| `/settings get drafting_llm` | Inspect a settings object |
| `/settings get drafting_llm.max_tokens` | Inspect a single setting |
| `/settings set safety.daily_email_cap 5` | Validate and save a typed setting |
| `/model` or `/models` | Interactive model selection |
| `/model drafting qwen2.5:14b-instruct` | Change the drafting model for its current provider |
| `/model scoring qwen2.5:7b-instruct` | Change only the scoring model |
| `/model embedding qwen3-embedding:0.6b` | Change the embedding model |

`/model` changes a model within its configured provider; use `/setup models` to switch providers or endpoints. Missing Ollama models selected through `/model` are downloaded before the new selection is saved. A model name without a role in chat applies to drafting.

Equivalent shell commands:

```sh
get-hired settings show
get-hired settings get drafting_llm.context_window
get-hired settings set safety.daily_email_cap 5
get-hired settings set sources.keywords '["rust","backend"]'
get-hired model drafting qwen2.5:14b-instruct
```

Boolean, number, list and object values use JSON syntax. Plain strings do not need JSON quoting. Use `null` to clear an optional field, and edit arrays as a whole. Chat commands avoid shell quoting:

```text
/settings set sources.keywords ["rust", "backend"]
/settings set scoring_llm.api_key null
```

Settings changes are type-checked before saving. Unknown or invalid keys and unsupported model configurations return an error. Changes preserve unrelated fields and unknown TOML tables. Credential values remain redacted in settings output, while context and output token limits remain visible. Use hidden setup prompts or environment variables when entering secrets so they do not enter shell history.

Database and data-directory moves are deliberately excluded from live settings edits: stop the agent, migrate its configuration and data together, then restart it against the new location.

## Gmail linking

Enable the Gmail API in your Google Cloud project and create an OAuth client of type **Desktop app**. Run `/connect gmail`, enter your client ID, hidden client secret and sender address, then follow the displayed Google consent link. The connection is saved after Get Hired verifies the Gmail address. If Google Cloud restricts your OAuth app to testing, add the sender to its test users and follow Google's refresh token rules.

Review outreach with `/drafts show <id>` and approve the exact draft with `/approve draft <id>` or its Telegram approval card. Drafts live in the Get Hired workspace. Live mode uses Gmail to send approved mail. Dry run simulates delivery. Use `/unlink gmail` to clear the local connection.

## Telegram linking

Create a bot using [BotFather](https://t.me/BotFather), then run:

```sh
get-hired link telegram
```

In chat, open `/connect` and choose **Telegram**. You can also go straight to pairing:

```text
/connect telegram
```

Paste the BotFather token into the hidden prompt. Open the one-time private-chat link displayed by the agent and press **Start**. The confirmation must match that link and arrive within the pairing window. Successful confirmation saves the authorized chat and enables Telegram.

Use `/remote` to keep the worker and Telegram updates active after closing chat. True keeps it running on the computer that started it. False stops its scheduler after the last console closes. The computer must stay awake and connected. See the [Linux](linux.md#continuous-operation) and [Windows](windows.md#continuous-operation) guides to configure automatic startup.

To configure tool connections, open `/mcp` and choose **Add a stdio server**. Enter the server's name, executable, and arguments. You can list configurations, test a connection, or remove a server from the same picker.

For an explicitly selected existing chat or group:

```sh
get-hired link telegram --chat-id 123456789
```

```text
/link telegram 123456789
```

Pairing temporarily disables this agent's Telegram polling to avoid competing `getUpdates` sessions. Failed or timed-out pairing leaves the integration disabled; rerun the command for a fresh link. If the bot has an existing webhook, remove that webhook in its other deployment before linking.

Use `/links` to inspect connection status. To disconnect:

```sh
get-hired unlink telegram
```

```text
/unlink telegram
```

Unlinking removes the saved token and chat binding locally. Revoke the token with BotFather separately if you also want to invalidate it at Telegram. Gmail can be configured and authorized interactively with `/setup gmail` (or `get-hired setup gmail`). The existing `get-hired gmail setup` and `get-hired gmail auth` commands remain available.

## Dashboard review

Open `/dashboard` in chat or run `get-hired dashboard`. Use **Tab** and **Shift+Tab** to move between views. **/** or **Ctrl+P** opens the view picker. Type part of a name and press **Enter**. **Esc** closes the picker or confirmation first, then the dashboard.

- **1 Home** shows workspace totals and a suggested next step. **r** reloads the database and keeps the selected record if it is still in the list. **p** pauses or resumes the worker.
- **2 Roles** starts with the 50 most recent listings. Press **m** for the top 50 scored or researched roles at or above your configured threshold, ranked across all saved listings. Press **m** again for recent roles. The details include fit reasons, source, role ID and the job description when available. To record progress in your shell, substitute that ID in `get-hired feedback ID interviewed`. Other outcomes include `replied`, `offer`, `rejected` and `withdrawn`.
- **3 Drafts** and **4 Applications** show all open work followed by up to 50 recent history items in each view. Chat shows the first 20 open items by default. Explicit status filters such as `/drafts sent` and `/apply submitted` still work. Use **↑/↓** or **j/k** to select a row. **PgUp/PgDn** page through the selected preview and **Home/End** jump to its first or last page.
- **5 Profile** lets you switch between the résumé and evidence with **e**. **6 Integrations** shows connection status and setup commands. **7 Audit** shows the 50 most recent events.

Check the destination and claims before approving an email. Check the form answers and open the saved screenshot before approving an application. Only answers included in the selected form appear in its preview. They may contain personal information. For a missing answer, use `get-hired answers add` in your shell, then `/apply prepare ID` in chat and inspect the new form. If a CAPTCHA interrupts submission, check the employer's portal and finish there if needed. Use **c** only after confirming that you submitted the form yourself.

Press **a** to approve or **x** to skip when offered. Read the confirmation and press **y** to proceed or **n** or **Esc** to cancel. In live mode, approval can deliver immediately. Offline demo and dry-run approvals simulate delivery and keep the item pending. Either `dry_run` or `safety.dry_run` being true enables dry run. Use `get-hired config set-dry-run false` to turn both off when ready. Skipping and recording manual completion update local records even in dry run. If the draft, recipient or form changes during review, refresh and check it again.

The dashboard needs an interactive UTF-8 terminal. Resize to at least 36 × 12 and enlarge the window if a confirmation cannot fit. Shrinking below the minimum cancels the confirmation. Set `NO_COLOR=1` for monochrome. Text direction and shaping depend on the terminal. With `TERM=dumb` or redirected input or output, use `get-hired status` and the plain list and show commands.

## Running and reviewing work

A chat window provides advice and explicit commands. Keep `serve` running, or enable the platform's supervised service, for scheduled background work:

```sh
get-hired serve --foreground
```

A typical chat review session:

```text
/status
/run --dry-run
/drafts
/drafts show DRAFT_ID
/apply
/apply show APPLICATION_ID
```

Plain conversation does not send messages or submit applications. Inspect the recipient, body/evidence or form/screenshot before using an explicit approval command. Dry-run approvals simulate delivery; turn dry-run off deliberately only after configuring and testing live integrations.

`/pause` and `/continue` update the shared background-work pause setting. The running service observes those changes, and the pause preference survives service restarts. In chat, `/resume PATH` means **import a resume file**; use `/continue` to resume background work. Closing chat does not stop a separately running service.

## Configuration reload

Setup, settings, model and integration commands save to the configuration file selected for that chat or CLI invocation. Chat refreshes its configuration after those commands.

A running `serve` watches its configuration file roughly once a second. It validates a changed configuration, stops the old polling/scheduled work, drains approved actions within its shutdown bound, and rebuilds the service using the new settings. Existing SQLite records and approval state remain available. Invalid updates keep the last working configuration; a database-path change requires a controlled stop and restart.

Configuration precedence remains defaults, file, `GET_HIRED__SECTION__KEY` environment variables, then explicit CLI flags. An environment override can therefore mask a saved file value. An explicit `--dry-run` keeps the running process in dry-run even when a file update requests live mode. Changes to a service's startup environment require restarting that service.

Use `get-hired doctor` to inspect setup and `get-hired doctor --probe-models` for model connectivity/structured-output checks. These diagnostics do not send outreach or submit applications.
