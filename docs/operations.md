# Operations guide

## Deployment checklist

1. Install the binary and optional browser/extraction dependencies.
2. Ingest and inspect your real profile; keep its ID stable when updating it.
3. Set absolute paths for the sidecar, watched resumes, database, screenshots, and resume upload.
4. Run `get-hired doctor`; use `doctor --probe-models` and integration-specific tests when configured.
5. Run a dry pass, inspect drafts and application screenshots, and seed sensitive answers.
6. Configure Gmail/Telegram if desired, then enable live delivery only when ready to review it.
7. Run `serve --foreground` under a supervisor; keep the model server reachable.

The service validates and reloads configuration-file changes automatically, draining approved actions before replacing its workers. Invalid updates retain the working settings. Storage-path and startup-environment changes require a controlled restart. Separate CLI commands load configuration each time. See the [interactive CLI guide](interactive-cli.md) and the single-file [Linux](linux.md) and [Windows](windows.md) launchers.

Run one agent process per SQLite database. Keep state on a persistent local volume. A process supervisor can restart a failed process; it cannot fix revoked OAuth tokens, unavailable models, expired browser sessions, or a changed employer form.

## Linux user service

The supplied installer uses the checkout as its working directory, so the browser sidecar remains available:

```bash
cargo build --locked --release --bin get-hired
bash deploy/install-service.sh \
  --repo "$PWD" \
  --config "$HOME/.config/get-hired/config.toml"
systemctl --user status get-hired
journalctl --user -u get-hired -n 100 --no-pager
```

To keep the user service running after logout and start it at boot:

```bash
sudo loginctl enable-linger "$USER"
```

Shell environment variables are not automatically inherited by a user service. The installed unit reads `~/.config/get-hired/environment` when present. Create that file with restrictive permissions, for example:

```text
OPENAI_API_KEY=YOUR_KEY
GITHUB_TOKEN=YOUR_READ_ONLY_TOKEN
```

```bash
chmod 600 "$HOME/.config/get-hired/environment"
systemctl --user daemon-reload
systemctl --user restart get-hired
```

Use `systemctl --user stop get-hired` before migrations, backups, or changing the executable. `/pause` suspends pipeline work through the review channel and its state survives restart; stopping the service stops all process activity. Use `/resume` in Telegram or `/continue` in the console when ready to continue.

## Containers

Install Docker Engine and the Docker Compose v2 plugin for the commands below. The repository includes a `Dockerfile` and `compose.yaml`. Review the compose configuration before starting it. Persist `/data` and mount your configuration at `/config/config.toml`; set paths inside TOML to their container paths, not the host paths:

```toml
database_path = "/data/get-hired.db"
data_dir = "/data"

[apply]
sidecar_script = "/app/sidecar/playwright/index.mjs"
screenshots_dir = "/data/screenshots"
```

Mount any watched resume/upload files and use those mounted paths in your profile and monitoring config. An Ollama server running on the host is not `localhost` from inside the container; use a reachable hostname or a configured network. Complete Gmail's interactive authorization before unattended container operation, or expose the configured loopback callback correctly for your environment.

```bash
mkdir -p agent-config
get-hired config generate -o agent-config/config.toml
get-hired profile template -o agent-config/profile.json
# Edit both files: real identity/preferences, providers, and source selection.
# Copy any upload resume to agent-config and use /config/FILE inside the profile.
docker compose build
# The image runs as UID/GID 10001. Give only that account access to this
# dedicated config directory after completing all host-side edits/authorization.
sudo chown -R 10001:10001 agent-config
sudo chmod 700 agent-config
sudo chmod 600 agent-config/config.toml
docker compose run --rm agent --config /config/config.toml profile ingest /config/profile.json --no-embed
docker compose run --rm agent --config /config/config.toml doctor
docker compose up -d
docker compose logs -f
```

The container supplies database/artifact paths through environment overrides. Generated config files are mode 0600 and initially host-owned; the ownership step above makes them readable by the image's UID 10001 without exposing them to other users. Apply it only to the dedicated `agent-config` directory.

The config mount is read-only. Configure and authorize Gmail on the host before the ownership change, then copy the resulting protected config into `agent-config/config.toml`. Use the same config for ingestion and serving. For later edits use `sudoedit agent-config/config.toml`, retain owner 10001 and mode 0600, then run `docker compose restart agent`. Other mounted resume files also need read access for UID 10001; keeping them inside the private `agent-config` directory is the simplest arrangement. Container images have their own toolchain/browser dependencies; validate a build on the host where you intend to deploy them.

Validate the image without credentials or external delivery:

```bash
docker build -t get-hired:local .
python3 scripts/container_smoke.py --image get-hired:local
```

The smoke test uses dedicated temporary volumes, runs as the image's non-root user, checks state and service restarts, and exercises local browser forms. It cleans up its containers and volumes. On restricted Linux hosts that report `veth ... operation not supported`, use `docker build --network host ...` and add `--network host` to the smoke command; normal Docker bridge networking must be available for the default Compose setup.

Do not run a local service and a container against the same database simultaneously. Browser session artifacts can contain personal data and credentials; protect the persistent data volume.

## Review and delivery recovery

### Uncertain email delivery

A network failure can happen after Gmail accepts a message but before the agent receives the response. Automatically retrying that send could contact someone twice. The harness records its send intent first and refuses to silently repeat an uncertain action.

```bash
get-hired actions list
```

Inspect the matching Gmail sent folder/thread. If a message was delivered, copy its actual Gmail message/thread IDs and reconcile:

```bash
get-hired actions reconcile DRAFT_ID \
  --message-id ACTUAL_GMAIL_MESSAGE_ID \
  --thread-id ACTUAL_GMAIL_THREAD_ID
get-hired drafts approve DRAFT_ID
```

The final command finishes local tracking using the recorded receipt. It does not resend a reconciled delivery. Only after confirming that nothing was sent:

```bash
get-hired actions retry DRAFT_ID --confirmed-not-sent
# Re-review the draft, then explicitly approve it again.
```

Never clear an uncertain intent simply because a command timed out.

### Application sessions and changed forms

```bash
get-hired apply list
get-hired apply show APPLICATION_ID
```

Preparation saves isolated browser state, reviewed answers, screenshots, and a review token. On restart, the sidecar restores the correct application state. If the page/session or required fields no longer match what you reviewed, submission stops. Refresh it and review the new screenshot before approving:

```bash
get-hired apply prepare APPLICATION_ID
# The old approval is invalidated; find the replacement record.
get-hired apply list --status pending_approval
get-hired apply show NEW_APPLICATION_ID
get-hired apply approve NEW_APPLICATION_ID
```

Re-preparation is blocked if the previous application already has a submission intent: inspect the employer portal before any further action. Submission requires an observed success receipt; a successful click alone does not establish completion. If the result is ambiguous, check the employer portal/email before retrying. Some portals have custom fields, multi-step flows, authentication, or confirmation wording outside the supported adapters. Finish those manually.

For CAPTCHA/manual completion, finish the application yourself and record a receipt:

```bash
get-hired apply complete APPLICATION_ID --receipt "Confirmation URL or your completion note"
```

This records an operator-reported result. It does not independently verify a remote portal. The agent never solves CAPTCHAs.

### Manual social DMs

```bash
get-hired drafts handoff DRAFT_ID
# Send the exported message in the platform yourself.
get-hired drafts complete DRAFT_ID --receipt "Conversation URL or completion note"
```

No LinkedIn/X automation is claimed. Manual completion records your report and is distinct from an API delivery receipt.

## Backups and upgrades

Stop the agent before copying SQLite files and application sessions. Copy the database, config, data/screenshots/session directories, and the source profile/resume together. If making a live SQLite backup, use SQLite's backup API rather than copying only the main database file while WAL writes are active.

Backups may contain sensitive personal data and OAuth secrets. Encrypt or restrict them like the live files. Restore onto an isolated dry-run instance first, run `doctor`, inspect status/history, and revalidate authorization before live operation.

Build the new version with `cargo build --locked --release --bin get-hired` for the supplied service, or `cargo install --path crates/cli --locked` for a PATH installation. Migrations run on database open. Keep a pre-upgrade backup and the previous executable for rollback; rolling back a binary does not automatically roll back a migrated schema.

## Troubleshooting

| Symptom | Check |
|---|---|
| No discovered jobs | `sources list`, `sources test SOURCE`, source filters, board slugs, audit errors. |
| Jobs stop after scoring | Threshold, excluded companies, model JSON errors, configured rubric and preferences. |
| No contact/draft found | Source pages must publish a supported address/profile URL near the named person; invented addresses are intentionally dropped. |
| Verification unavailable | Provider credentials, JSON support, deadline, context capacity; the message remains blocked. |
| Context budget exceeded | Shorten input or configure the model/server's supported `context_window`; the budget is deliberately conservative. |
| Chat uses fake answers | Use `--faux` only for offline exploration; normal chat uses the configured drafting provider. |
| Browser fails to launch | Sidecar absolute path, `npm install`, installed Playwright Chromium, system browser permissions. |
| Missing required answer | Add an exact answer-bank pattern and prepare the application again; inspect sensitive fields manually. |
| PDF import is empty | Install Poppler and use a PDF text layer; scanned documents require OCR first. |
| GitHub 403/rate limit | Token permissions and rate-limit reset; polling preserves old evidence and retries. |
| OAuth failure after downtime | `gmail test`, consent-screen state, permitted users, refresh-token validity; reauthorize if needed. |
| Duplicate service/process | Check user service and containers; run one instance per database. |
| Delivery stays pending | Check dry-run at both config levels and CLI; check `actions list` for an uncertain send. |

Use `get-hired audit --limit 100`, service logs, and `status` together. Do not publish raw logs or exports without checking them for candidate data, message bodies, contact details, and credentials.

## Refresh a draft after profile changes

If resume changes remove evidence cited by an unsent draft, verification blocks delivery. Generate a replacement with current evidence:

```bash
get-hired drafts regenerate DRAFT_ID
get-hired drafts show NEW_DRAFT_ID
get-hired drafts approve NEW_DRAFT_ID
```

Regeneration skips the old draft and creates a new approval identity. An uncertain send intent must be reconciled first. Editing a draft preserves its evidence references; regenerate it when the supporting evidence itself changed.
