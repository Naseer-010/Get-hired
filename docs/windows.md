# Run Get Hired on Windows

Install Node.js 20 or newer with npm on Windows x64. Run these commands in PowerShell or Command Prompt.

```powershell
npm install -g get-hired@0.1.2
get-hired --version
get-hired
```

Choose the offline demo to try the console with sample data, or use the setup wizard to select your models, add a profile and choose job sources. The [interactive CLI guide](interactive-cli.md) covers recurring searches, Gmail, Telegram and approvals. Use the [dependency guide](distribution.md#optional-dependencies) for browser applications or document import.

## Everyday commands

```powershell
get-hired setup models
get-hired settings show
get-hired status
get-hired doctor
get-hired config path
```

For a local model, install and start Ollama before testing the configured endpoint. Open `/setup models` to switch providers. Use `/search` and `/dashboard` inside the console to find and review work.

## Continuous operation

Set `/remote` to True to keep the worker active after you close chat. The PC needs to stay awake and connected. You can also keep the worker in a foreground terminal and stop it with Ctrl+C.

```powershell
get-hired serve --foreground
```

For sign-in startup, create a per-user task in Windows Task Scheduler. Set the program to the absolute path of the installed native `get-hired.exe`, use arguments `--config "C:\path\to\config.toml" serve --foreground`, and set the trigger to **At log on**. The native executable is inside `native` in the scoped Windows package under the global npm installation. Run the task under your own account with the same configuration and model endpoint you verified in the console.

## Migrate an existing installation

Stop the worker and back up its configuration and data. If the old installer created a scheduled task, stop and disable the `GetHired-<your account SID>` task before starting the new command against the same database. To reuse the old installer’s default profile and configuration, pass its configuration explicitly.

```powershell
get-hired --config "$env:LOCALAPPDATA\GetHired\config.toml"
```

Use the path you configured if the installation used a custom location. Leave the former data directory in place until you have verified the profile and integration settings. Review `apply.sidecar_script` if it still points to files in the old installation. For browser setup or recovery of an uncertain external action, see the [operations guide](operations.md).

## Troubleshooting

- **Missing command.** Run `where.exe get-hired`. Add the directory printed by `npm prefix -g` to your user PATH if needed.
- **PowerShell blocks the script shim.** Use `get-hired.cmd`, which npm generates during installation. In PowerShell that also works for `get-hired.cmd --version`.
- **Missing native binary.** Use the pinned version above. If npm omits optional dependencies, run `npm install -g --include=optional get-hired@0.1.2`.
- **No scheduled work.** Check `/status`, `/continue`, the configured sources and model endpoint, and the current worker process.
