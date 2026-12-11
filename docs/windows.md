# Run get-hired on Windows with Ollama

Download **[Get-Hired-Windows.cmd](../Get-Hired-Windows.cmd)** and double-click it. This is the only file you need to copy. When downloading through GitHub, use the file's **Raw / Download** control and keep the `.cmd` extension.

The file contains the application source and its setup wizard. It does not contain model weights or installed dependencies. First setup requires internet access and may request Windows installation permission for C++ build tools. You do not need to install Git, Docker, WSL, or a Python environment to use the guided profile form.

## What happens on first launch

1. Choose the scoring, drafting, and embedding models; accept the defaults to start.
2. Choose whether to enable supported browser applications.
3. The launcher installs missing Rust/MSVC build tools, Ollama, and Node.js through the official installers/Windows Package Manager (bootstrapping WinGet if needed), builds the bundled application, and installs Playwright Chromium when enabled.
4. It checks Ollama's installed models and **pulls only missing tags**. Interrupted model downloads can be resumed by starting the launcher again.
5. Enter your identity, skills, work experience, projects, education, resume upload path, and job preferences in the guided form.
6. Select job sources, search cadence, caps, GitHub monitoring, and optional Gmail/Telegram integrations.
7. The launcher ingests your profile, probes local structured generation, and offers to start the agent in the background and at future sign-ins.

The initial setup defaults to **dry-run**. Browsing and local inference still run; email delivery and application submission are simulated until you choose live mode. Every real email/submission still requires a human approval action.

Use Windows 10 22H2 or Windows 11 on an x64 PC with an up-to-date NVIDIA driver. Allow about **40 GB of free disk space** for the default models, build tools, compiler cache, browser, and runtime. If a tool installer requires a restart, restart Windows and run the same file again; settings are retained.

## Suggested models for RTX 4080, 16 GB VRAM and 48 GB RAM

| Role | Default | Published download size | Reason |
|---|---|---|---|
| Scoring/research and drafting/verification/chat | `qwen2.5:14b-instruct` | 9.0 GB | A practical instruction-model starting point, with documented structured/JSON output support. Sharing it between roles avoids swapping two large chat models. |
| Embeddings | `qwen3-embedding:0.6b` | 639 MB | Small local embedding model. |
| Faster/lighter chat alternative | `qwen2.5:7b-instruct` | 4.7 GB | Leaves more GPU headroom and generally requires less inference work, with a quality tradeoff. |

Sizes and model capabilities are from the official [Qwen2.5 14B](https://ollama.com/library/qwen2.5:14b-instruct), [Qwen2.5 7B](https://ollama.com/library/qwen2.5:7b-instruct), and [Qwen3 Embedding](https://ollama.com/library/qwen3-embedding:0.6b) listings. These are recommendations for this workflow, not GPU benchmarks or a guarantee of a particular speed. Context, other GPU applications, and Windows display memory also consume VRAM; system RAM does not provide GPU-speed memory.

The launcher starts at **16,384 context tokens** and processes one request at a time when it starts its own Ollama server. It creates local aliases with an explicit `num_ctx`, so the chosen context is applied even if an existing Ollama tray server has another default. With the same chat model selected for both roles, both use one `get-hired-chat:latest` alias. Aliases share the underlying downloaded weights.

An already running Ollama server retains its own concurrency settings. Close other GPU-heavy applications if needed; use launcher option **6** to see `ollama ps` and actual CPU/GPU placement. Try the 7B model or a smaller context if you need more headroom. Choosing a custom model is supported, but it must reliably return JSON and follow evidence-verification instructions; startup diagnostics reject invalid responses.

## Change models later

Run the same `.cmd` file and choose **3 — Change/pull Ollama models**. Enter any compatible local Ollama tags for the three roles. The launcher stops the running agent, downloads missing tags, updates the configuration/context aliases, refreshes profile embeddings, tests the models, and offers to restart.

Existing model downloads are kept for reuse. This launcher uses the local Ollama API at `127.0.0.1:11434`; cloud model tags are rejected by the model form. Model routing is deliberately managed through option 3 rather than inherited cloud-provider environment variables.

## Menu and configuration

| Option | Action |
|---|---|
| **1** | Start/restart the background agent and enable sign-in startup. |
| **2** | Run visibly in the current window; Ctrl+C stops it. |
| **3** | Change models, pull missing models, and update local inference settings. |
| **4** | Edit your profile through the guided form or JSON editor. |
| **5** | Configure Gmail OAuth, Telegram notifications, and a GitHub token. |
| **6** | View status, probe local models, and inspect Ollama model placement. |
| **7** | Open chat to review and control the agent; use `/help` for commands. |
| **8** | Open the data folder and advanced TOML configuration. Restart with option 1 after edits. |
| **9** | Stop the agent and remove sign-in startup. |
| **A** | Add a reusable factual application answer, including sensitive work-authorization/sponsorship answers. |
| **L** | Switch between dry-run and live delivery, then restart. |
| **S** | Repeat full setup. |
| **0** | Close the launcher menu; an enabled background task continues. |

Advanced settings retain the normal application schema, including scoring weights, six-field UTC cron schedules, source lists, GitHub scope/cadence, answer handling, and model timeouts. Use the model menu for model changes; launcher-owned application paths remain within its installation directory.

The guided form records facts you provide; attaching a PDF/DOCX sets the browser upload path without claiming to have parsed its contents. You can edit the generated profile JSON directly. Automatic PDF/DOCX text ingestion in the standalone CLI has separate Poppler/Python prerequisites described in the main README.

Gmail is optional: create a Google Desktop OAuth client with Gmail API access, then enter its client ID/secret and sender address in option 5 and complete browser consent. Telegram is optional: supply a bot token and numeric chat ID. A GitHub token enables only the monitoring scope you select; private activity requires explicit opt-in. These integrations still need your account permissions and credentials.

## Where your data lives

Agent data and its bundled runtime are under `%LOCALAPPDATA%\GetHired`:

- `Get-Hired-Windows.cmd`: installed copy of the same one-file launcher.
- `config.toml`: application configuration.
- `launcher-settings.json`: chosen models and installation checkpoints.
- `profile.json`: your editable, factual profile.
- `data\get-hired.db`: opportunities, evidence, drafts, approvals, and learning.
- `secrets.dpapi`: integration credentials encrypted for your Windows account using DPAPI.
- `logs`: background service and Ollama startup logs.
- `sources`, `build-cache`, `bin`, and `browsers`: bundled source extraction and installed runtime.

Ollama model weights stay in Ollama's normal model directory (typically `%USERPROFILE%\.ollama\models`), and prerequisite tools use their standard installation locations. Existing Ollama downloads are reused.

The directory ACL is restricted to your user. Credentials supplied by the integration wizard are loaded into the agent process; tokens temporarily written during Gmail authorization are moved back into DPAPI storage. Administrators or malware running as your account are outside this protection boundary. Keep source/config backups as needed; DPAPI secrets are tied to the Windows account/machine and may require reauthorization on another PC.

## Continuous operation

Background operation uses a per-user Windows Scheduled Task, started now and at sign-in. It restarts the agent after failures and writes logs without keeping a console open. **Stay signed in and keep the PC awake and online**; this does not run while Windows is shut down, asleep, or logged off. Locking the screen is different from logging off.

Use option 9 to stop and disable it. Stopping a scheduled task can terminate an in-flight process; durable action intents prevent silent duplicate sends/submissions after restart. Reconcile an uncertain external action as explained in the operations guide. Foreground mode supports the application's Ctrl+C shutdown.

The launcher keeps Ollama separate: stopping get-hired does not close an Ollama instance that other applications may use.

## Troubleshooting and verification

| Symptom | Action |
|---|---|
| `winget` missing | Install Microsoft's **App Installer** from Microsoft Store, then run the same file again. |
| Installer requests a reboot | Restart Windows and rerun the launcher; completed setup/downloads are reused. |
| C++ or Windows SDK build error | Use Visual Studio Installer to install/repair **Desktop development with C++**, then rerun. |
| Models cannot be pulled | Check internet access and the exact local Ollama tag; retry option 3. |
| Model/context failure | Choose the recommended models, lower context if memory is tight, or increase the timeout in option 3. Inspect option 6 and logs. |
| No approval notification | Check Telegram settings, or review work through option 7. Pending notifications are retained. |
| Need to inspect the embedded source | The plain PowerShell source is in this file before the Base64 ZIP, and the source is extracted under `sources` during installation. |

Maintainers rebuild the single file after source changes with:

```text
python scripts/package_windows_launcher.py
python scripts/package_windows_launcher.py --check
python scripts/test_windows_bundle.py
powershell -NoProfile -File scripts/test_windows_launcher.ps1 -AgentBinary target\debug\get-hired.exe
Get-Hired-Windows.cmd verify-bundle
```

The automated launcher checks use a mocked Ollama server and do not install software or contact recipients. Windows CI additionally compiles the application, runs the real batch wrapper/PowerShell 5.1 checks, and runs the browser fixtures on Windows. A full first-time installer/UAC and GPU inference run still depends on the actual PC.
