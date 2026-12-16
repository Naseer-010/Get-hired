# Run get-hired on Linux

Download `Get-Hired-Linux.run` from the [release assets](https://github.com/Naseer-010/Get-hired/releases). This launcher supports Debian/Ubuntu and Arch families, including distributions identified through `ID_LIKE`. Run it from the download directory.

```bash
chmod +x Get-Hired-Linux.run
./Get-Hired-Linux.run
```

You can also use `bash Get-Hired-Linux.run` without changing its executable permission. Run it as your normal user. The installer asks before using administrator privileges for system packages.

The file embeds checksummed application source. Internet access is needed for dependencies, the first Rust build, browser downloads and selected Ollama models. Git and Docker are optional. Allow roughly 40 GB of free space for a local-model installation and build cache; actual use depends on your models. Keep your GPU driver installed and current.

If a release has no launcher assets yet, [build the launcher from source](distribution.md#build-source-launchers).

## First startup

1. Install missing build and resume-extraction dependencies after reviewing the package prompt. Debian uses `apt-get`; Arch uses `pacman -S --needed`, without a partial database refresh or automatic system upgrade.
2. Install a user-local Rust stable toolchain if needed, verify/extract the embedded source, and build the release binary.
3. Optionally install Ollama using its official Linux installer. You can instead choose a hosted model API or the offline demo.
4. Follow the native setup wizard: choose models, enter/import your factual profile, choose sources and monitoring, set schedules and delivery limits, and optionally link Telegram. Missing selected Ollama models are pulled before the selection is saved.
5. When browser applications are enabled, install Node.js 20+ and Playwright Chromium. If necessary the launcher downloads a user-local Node 22 archive and checks its SHA256. Debian browser libraries use Playwright's dependency installer; Arch installs its `chromium` package to supply shared libraries, then tests the bundled Chromium. Playwright does not officially list Arch as a supported host, so the launch probe must succeed on your distribution.
6. Optionally start a supervised background service, then enter the get-hired console. Type `/help`.

Setup saves each completed section. If interrupted, run the same file again; existing configuration, model downloads and profile data are reused. For example, `./Get-Hired-Linux.run setup profile` repeats only profile setup.

## Everyday commands

```bash
./Get-Hired-Linux.run                       # Open the console after setup
./Get-Hired-Linux.run menu                  # Platform and service controls
./Get-Hired-Linux.run setup models          # Providers, endpoints and model settings
./Get-Hired-Linux.run models drafting qwen2.5:14b-instruct
./Get-Hired-Linux.run link telegram
./Get-Hired-Linux.run settings show
./Get-Hired-Linux.run settings set safety.daily_email_cap 5
./Get-Hired-Linux.run start
./Get-Hired-Linux.run status
./Get-Hired-Linux.run stop
./Get-Hired-Linux.run serve                 # Foreground; Ctrl+C stops
```

In the console, use `/setup`, `/settings`, `/model`, `/link telegram`, `/links`, `/pause`, `/continue` and review commands. See the [interactive CLI guide](interactive-cli.md) for syntax, profile import, Telegram pairing and configuration reload. Closing the console leaves a separate service running. Local Ollama started for interactive use remains available independently.

For a 16 GB VRAM GPU, start with `qwen2.5:14b-instruct` for scoring/drafting and `qwen3-embedding:0.6b` for embeddings. Choose `qwen2.5:7b-instruct` for a smaller chat model. A 16,384-token context is the starting default; reduce it if other applications consume VRAM. Memory use and generation speed depend on your machine and model configuration.

Use `/setup models` to change providers. `/model drafting MODEL` changes a model within the current provider and prepares missing Ollama weights. Valid settings automatically reload in the background service; database moves require a controlled stop and restart.

## Continuous operation

`start` writes a **systemd user service**, enables it and starts it now. It restarts after failures. To view logs:

```bash
journalctl --user -u get-hired.service -f
systemctl --user status get-hired.service
```

To continue after logout, accept the installer's lingering prompt or run:

```bash
sudo loginctl enable-linger "$USER"
```

Keep the machine awake, powered and connected. Shutdown or sleep stops processing. A remote Ollama endpoint must remain reachable. The launcher starts an installed local Ollama daemon when a configured loopback endpoint needs one; unattended startup never installs packages or downloads models.

`stop` stops the service; it remains enabled for later sign-ins. To disable automatic startup:

```bash
systemctl --user disable --now get-hired.service
```

Without a systemd user manager, `start` falls back to foreground operation. Run `serve` in a persistent terminal, tmux session or your own process supervisor. An open console alone does not schedule background work.

## Files and privacy

| Content | Default location |
|---|---|
| Configuration and saved integration credentials | `~/.config/get-hired/config.toml` |
| SQLite database, profile and screenshots | `~/.local/share/get-hired/` |
| Installed launcher, binary, source and browser/runtime tools | `~/.local/share/get-hired/launcher/` |
| Cargo build cache | `~/.cache/get-hired/launcher/` |
| User service | `~/.config/systemd/user/get-hired.service` |
| Ollama weights | Ollama's configured model directory |

XDG directory overrides are honored. `GET_HIRED_CONFIG`, `GET_HIRED_DATA_ROOT` and `GET_HIRED_INSTALL_ROOT` can select other locations; use the same values consistently. An existing configuration's storage paths remain authoritative. Native settings writes use mode `0600`; the launcher uses a private umask. Credentials in configuration are protected by file permissions, not encrypted. Keep backups private.

To update, run a newer `.run` file. The bundled source hash controls rebuilding; profile/configuration are retained. Stop the background service during a launcher upgrade, rerun browser setup if needed, then start it again. If a build fails, the previous binary remains available. A crashed installer can leave `launcher/.install-lock`; remove that empty directory only after confirming no installation is running.

## Troubleshooting and verification

- Use `./Get-Hired-Linux.run help` or `verify-bundle` without installing anything.
- Run native `doctor --probe-models` through the installed binary and the same config to check structured output and connectivity.
- If Arch's package mirror returns 404, perform your normal full system upgrade before retrying. The launcher does not run `pacman -Sy`.
- If Chromium cannot launch, read the dependency output and verify the distro's shared libraries. Other features can run with `apply.enabled=false`.
- PDF import needs a text layer and Poppler; scanned documents need OCR first. DOCX needs Python 3.
- Pair Telegram with `/link telegram`, open the one-use link and press Start. See the interactive guide for existing webhook/polling conflicts.

Maintainer checks:

```bash
python3 scripts/package_linux_launcher.py
python3 scripts/package_linux_launcher.py --check
python3 scripts/test_linux_launcher.py
bash Get-Hired-Linux.run verify-bundle
```

The Linux launcher tests mock packages, builds and service operations. They verify source integrity, supported-family detection, failure handling, quoting and unattended behavior without modifying the host. They do not replace a clean-machine Debian/Arch installation or GPU inference check.
