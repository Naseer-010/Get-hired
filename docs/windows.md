# Run get-hired on Windows

Download [Get-Hired-Windows.cmd](https://github.com/Naseer-010/Get-hired/releases) from the release assets, keep the `.cmd` extension, and double-click it. This is the single file you need to copy to a 64-bit Windows 10/11 x64 PC. No Git, Docker or WSL is required.

The file embeds application source and its setup bootstrap. It downloads dependencies and builds the application on your PC. First setup needs internet access, may request installation permission, and can take several minutes. Allow roughly 40 GB of free space for tools, build cache, browser and local models. Keep your NVIDIA driver current.

If a release has no launcher assets yet, [build the launcher from source](distribution.md#build-source-launchers).

## First startup

1. Choose whether to install browser-application support.
2. The launcher installs missing Rust/MSVC build tools, builds the bundled application, and installs Node.js/Playwright Chromium when enabled. Windows Package Manager is bootstrapped if necessary. If an installer requests a reboot, reboot and run the same file again.
3. Optionally install Ollama. Choose your provider and models in get-hired's **native terminal wizard**: local Ollama, a hosted API, or the offline demo. Selected missing Ollama models are pulled before use; installed weights are reused.
4. Enter/import your factual profile, experience, projects, education and preferences. Choose sources, monitoring, schedules and safety limits. Telegram linking is optional.
5. Optionally enable background execution at Windows sign-in, then enter the console. Type `/help`.

Setup defaults to dry-run. Live delivery still requires explicit approval. The console and setup belong to get-hired; other coding-agent CLIs are not dependencies or model backends.

The guided profile form needs no Python. Automatic PDF extraction requires Poppler's `pdftotext` on PATH; DOCX extraction requires Python 3 on PATH. You can use the guided form, JSON, TOML, Markdown or text when those optional document tools are unavailable. Review model-parsed facts before using them.

## Models for your RTX 4080

For your 16 GB VRAM / 48 GB RAM PC, the native local defaults are:

| Role | Model | Approximate download |
|---|---|---|
| Scoring and drafting/chat | `qwen2.5:14b-instruct` | 9 GB, reused between roles |
| Embeddings | `qwen3-embedding:0.6b` | 639 MB |
| Smaller chat option | `qwen2.5:7b-instruct` | 4.7 GB |

The starting chat context is 16,384 tokens. Ollama context aliases reuse base weights; the selected context and role are included in alias identity. Actual VRAM use depends on context, parallel requests and other GPU applications. Reduce context or choose the 7B model if memory is tight. See the official [Qwen2.5](https://ollama.com/library/qwen2.5) and [embedding](https://ollama.com/library/qwen3-embedding) model pages.

Change models from the console:

```text
/model
/model drafting qwen2.5:7b-instruct
/model scoring qwen2.5:14b-instruct
/model embedding qwen3-embedding:0.6b
/setup models
```

`/setup models` also changes providers and endpoints. Missing Ollama models are pulled before saving. The launcher preserves native selections at later startups. The background bootstrap can start installed Ollama at the standard local `127.0.0.1:11434` endpoint; custom/remote servers must remain available independently.

## Console and platform controls

The file opens the console after initial setup and on subsequent launches. Use:

```text
/settings
/settings get
/settings set safety.daily_email_cap 5
/setup profile
/link telegram
/links
/status
/run --dry-run
/drafts
/apply
/pause
/continue
/help
```

For Telegram, create a bot through BotFather, enter its token at the hidden prompt, open the one-time link and press **Start** in your private chat. Pairing verifies that confirmation before enabling the integration. `/unlink telegram` removes the saved binding. The agent sends digests, approval cards and notices while its service is running.

The [interactive CLI guide](interactive-cli.md) covers every setup section, settings/model syntax, linking, review and live reload. Use `/setup gmail` for hidden client-secret entry and browser OAuth consent. The existing `gmail setup` / `gmail auth` commands also remain available.

After `/quit`, the platform menu offers:

| Option | Action |
|---|---|
| 1 | Open the console |
| 2 | Start the background agent and enable sign-in startup |
| 3 | Run the background worker in this window |
| 4 | Guided settings and profile sections |
| 5 | Choose models |
| 6 | Link Telegram |
| 7 | Status and diagnostics |
| 8 | Open the configuration and data folder |
| 9 | Stop the agent and disable sign-in startup |
| S | Repeat full setup |
| 0 | Close the menu |

Valid settings changes reload in the running service. Closing chat does not stop a separate background agent. Storage-path changes require a controlled service restart. The managed Windows installation keeps its storage and browser-sidecar paths under its installation root.

## Continuous operation

The launcher creates a per-user Windows Scheduled Task. It starts now and at sign-in, restarts after failures and saves logs. **Stay signed in and keep the PC awake and online.** It does not process work during sleep, shutdown or logout; locking the screen is supported.

Use menu option 9 to stop and disable it. Foreground mode supports Ctrl+C and drains approved actions within a bounded shutdown period. Stopping the Scheduled Task can terminate work immediately; durable action intents block silent duplicate sends/submissions. Reconcile uncertain actions using the operations guide.

Stopping get-hired leaves Ollama available for other applications. Background startup requires a completed interactive setup and never installs dependencies or pulls models.

## Files, credentials and upgrades

Everything managed by this launcher lives under `%LOCALAPPDATA%\GetHired`:

| Content | Location |
|---|---|
| Installed copy of the launcher | `Get-Hired-Windows.cmd` |
| Native settings and saved integration credentials | `config.toml` |
| Installation checkpoints | `launcher-settings.json` |
| Canonical profile / working profile | `profile.json` or `data\profile.json` / SQLite |
| Database | `data\get-hired.db` |
| Background and Ollama logs | `logs\` |
| Source, binary, build cache and browser | `sources\`, `bin\`, `build-cache\`, `browsers\` |

Ollama retains its normal model directory, typically `%USERPROFILE%\.ollama\models`. Prerequisite tools use their normal installation locations.

The installation directory ACL is restricted to your Windows account. The common native wizard stores API keys and integration tokens in `config.toml`; this file is protected by permissions, not encryption. Hidden prompts and settings-output redaction prevent routine display of tokens. Keep backups private.

When upgrading from the earlier Windows-only wizard, legacy Telegram/Gmail credentials are migrated once from `secrets.dpapi` into the protected native configuration and removed from the old credential map. The migration prevents old environment values from undoing `/link` or `/unlink`. Any saved legacy GitHub token remains DPAPI protected. Launcher processes clear inherited `GET_HIRED__...` overrides so native settings remain authoritative; standard provider API-key variables and `GITHUB_TOKEN` are supported.

To upgrade, run the newer `.cmd`. Source checksums control rebuilding while preserving your profile/database and native settings. Re-run setup when adding browser support or prerequisite tools.

## Verification and troubleshooting

```text
Get-Hired-Windows.cmd verify-bundle
```

- Installer/reboot errors: resolve the displayed error, reboot if requested, and rerun the same file.
- Ollama errors: check that `ollama serve` or the tray application is reachable; inspect `logs\ollama.*.log` and use `/setup models`.
- No mobile messages: check `/links`, run `/link telegram` again, and ensure the worker is running. A bot cannot simultaneously use another deployment's webhook or competing polling session.
- No new work: check `/status`, `/continue`, source filters and service logs.
- Failed model output: run the installed binary with `--config` pointing to this installation's file and `doctor --probe-models`.

Maintainers regenerate with `python scripts/package_windows_launcher.py`. CI checks bundle determinism, native Windows compilation, PowerShell 5.1, the real CMD wrapper and browser fixtures. Installer/UAC and GPU behavior still need validation on the actual PC; mock tests do not claim to perform a clean-machine installation.
