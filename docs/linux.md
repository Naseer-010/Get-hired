# Run Get Hired on Linux

Install Node.js 20 or newer with npm on x64 Linux with glibc and OpenSSL 3. On Ubuntu 22.04 the OpenSSL package is `libssl3`.

```sh
npm install -g get-hired@latest
get-hired --version
get-hired
```

The CLI opens its setup wizard on first run. Choose the offline demo to try sample data, or configure a local Ollama instance or a hosted model. The [interactive CLI guide](interactive-cli.md) covers setup, model selection and reviews. Use the [dependency guide](distribution.md#optional-dependencies) if you want browser applications or PDF and DOCX import.

## Everyday commands

```sh
get-hired setup models
get-hired settings show
get-hired status
get-hired doctor
get-hired config path
```

In the console, use `/search` and `/dashboard` to find and review matches. Use `/pause` and `/continue` to control background work.

## Continuous operation

Use `/remote` in the console to allow the worker to keep running after chat closes. Keep the machine awake and online, with the configured model endpoint reachable. To supervise the worker in a persistent terminal, run:

```sh
get-hired serve --foreground
```

For automatic startup, see the [systemd user service](operations.md#linux-user-service). The service runs the native executable directly and supports graceful shutdown.

## Migrate an existing installation

Back up the configuration and data while the worker is stopped. If the old installer enabled the user service, stop and disable it before starting the npm-installed CLI against the same database.

```sh
systemctl --user disable --now get-hired.service
get-hired --config "$HOME/.config/get-hired/config.toml"
```

Use your actual config path if you set `XDG_CONFIG_HOME` or `GET_HIRED_CONFIG` or chose a custom location. The existing file still controls where profile data and credentials live. For browser applications, review `apply.sidecar_script` and reinstall browser dependencies if the path points to the old installation. Keep the old directory until you have verified the migration and backed up its data.

## Troubleshooting

- **Command missing.** Make sure `$(npm prefix -g)/bin` is on PATH. Use `command -v get-hired` to identify the command you are running.
- **Missing OpenSSL.** Install the distribution’s OpenSSL 3 runtime libraries. See [distribution requirements](distribution.md#build-the-distributions).
- **Model unavailable.** Start your Ollama instance or check the hosted endpoint. Use `get-hired doctor --probe-models` to test model connectivity.
- **An optional feature fails.** Check the [integration boundaries](verification.md) and [operations guide](operations.md).
