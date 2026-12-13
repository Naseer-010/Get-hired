#!/usr/bin/env bash
# Source template. package_linux_launcher.py appends a verified deterministic ZIP.
set -euo pipefail
umask 077
GH_BUNDLE_SHA256='@@BUNDLE_SHA256@@'
GH_SOURCE_VERSION='@@SOURCE_VERSION@@'
GH_LAUNCHER_PATH=${BASH_SOURCE[0]}
GH_OWNED_OLLAMA_PIDS=()
GH_AGENT_PID=''
GH_STOP_REQUESTED=0

log() { printf '%s\n' "$*" >&2; }
fail() { log "get-hired: $*"; return 1; }
confirm() {
  local answer
  printf '%s [y/N] ' "$1" >&2
  IFS= read -r answer || return 1
  [[ "$answer" == y || "$answer" == Y || "$answer" == yes || "$answer" == YES ]]
}
absolute_path() { case "$1" in /*) printf '%s\n' "$1";; *) printf '%s/%s\n' "$PWD" "$1";; esac; }
initialize_paths() {
  GH_LAUNCHER_PATH=$(absolute_path "$GH_LAUNCHER_PATH")
  GH_DATA_ROOT=$(absolute_path "${GET_HIRED_DATA_ROOT:-${XDG_DATA_HOME:-$HOME/.local/share}/get-hired}")
  GH_INSTALL_ROOT=$(absolute_path "${GET_HIRED_INSTALL_ROOT:-$GH_DATA_ROOT/launcher}")
  GH_CONFIG_FILE=$(absolute_path "${GET_HIRED_CONFIG:-${XDG_CONFIG_HOME:-$HOME/.config}/get-hired/config.toml}")
  GH_CACHE_ROOT=$(absolute_path "${XDG_CACHE_HOME:-$HOME/.cache}/get-hired/launcher")
  GH_BINARY="$GH_INSTALL_ROOT/bin/get-hired"
  GH_SOURCE="$GH_INSTALL_ROOT/sources/$GH_SOURCE_VERSION"
  GH_RUNTIME="$GH_INSTALL_ROOT/runtime"
  GH_INSTALLED_LAUNCHER="$GH_INSTALL_ROOT/Get-Hired-Linux.run"
  GH_UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
  GH_UNIT_FILE="$GH_UNIT_DIR/get-hired.service"
  GH_CONFIGURED="$GH_INSTALL_ROOT/configured-$(printf '%s' "$GH_CONFIG_FILE" | sha256sum | cut -c1-16)"
  export PATH="$GH_INSTALL_ROOT/tools/node/bin:${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.local/bin:$PATH"
  export PLAYWRIGHT_BROWSERS_PATH="$GH_INSTALL_ROOT/tools/browsers"
}

show_help() {
  cat <<'HELP'
get-hired: one Linux file, user-owned agent and configuration

  ./Get-Hired-Linux.run                  Install if needed, then open chat
  ./Get-Hired-Linux.run tui [--faux]      Open chat (/setup, /connect, /mcp, /profile)
  ./Get-Hired-Linux.run dashboard [--faux]
                                         Review opportunities and activity
  ./Get-Hired-Linux.run setup [section]  Run the native setup wizard
  ./Get-Hired-Linux.run browser          Install optional browser support
  ./Get-Hired-Linux.run models [role] [model]
  ./Get-Hired-Linux.run link [telegram] [--chat-id ID]
  ./Get-Hired-Linux.run unlink [telegram]
  ./Get-Hired-Linux.run menu              Console, settings, and service controls
  ./Get-Hired-Linux.run start             Enable/start the user systemd service
  ./Get-Hired-Linux.run stop              Stop it (does not delete data)
  ./Get-Hired-Linux.run status            Show service status
  ./Get-Hired-Linux.run serve [--faux]    Foreground worker; never installs anything
  ./Get-Hired-Linux.run verify-bundle     Check embedded source SHA256; no installs
  ./Get-Hired-Linux.run help

Supports Debian/Ubuntu and Arch families, including ID_LIKE derivatives.
Installation asks before sudo, Rustup, Node downloads, browser setup, or Ollama.
State: XDG config/data/cache directories; existing profiles and config are retained.
GET_HIRED_CONFIG and GET_HIRED_INSTALL_ROOT may select other absolute paths.
Background operation after logout requires systemd user lingering. Without a user
systemd manager, use foreground serve in a persistent terminal or your supervisor.
Models are chosen in the native wizard, which pulls missing Ollama models before use.
Stopping the console leaves Ollama available to the background agent.
HELP
}

bundle_bytes() {
  awk '/^#==GET_HIRED_SOURCE_ZIP==$/ {payload=1; next} payload {print}' "$GH_LAUNCHER_PATH" | base64 --decode
}
verify_bundle() {
  [[ "$GH_BUNDLE_SHA256" =~ ^[a-f0-9]{64}$ ]] || fail 'Use the generated Get-Hired-Linux.run, not its source template.'
  local actual
  actual=$(bundle_bytes | sha256sum)
  actual=${actual%% *}
  [[ "$actual" == "$GH_BUNDLE_SHA256" ]] || fail 'Embedded source checksum mismatch. Download a fresh launcher; nothing was installed.'
  log "Verified embedded source: $GH_BUNDLE_SHA256"
}
extract_source() {
  local destination=$1 temporary
  verify_bundle
  command -v python3 >/dev/null || fail 'Source extraction needs Python 3; verify-bundle itself does not.'
  temporary=$(mktemp)
  if ! bundle_bytes > "$temporary"; then rm -f -- "$temporary"; return 1; fi
  if ! python3 - "$temporary" "$destination" <<'PY'
import pathlib, stat, sys, zipfile
archive_path, destination = sys.argv[1:]
root = pathlib.Path(destination)
if root.exists() and any(root.iterdir()):
    raise SystemExit('Extraction destination must be empty')
root.mkdir(parents=True, exist_ok=True)
root = root.resolve()
with zipfile.ZipFile(archive_path) as archive:
    names = set()
    if sum(item.file_size for item in archive.infolist()) > 64 * 1024 * 1024:
        raise SystemExit('Source archive is unexpectedly large')
    for item in archive.infolist():
        name = pathlib.PurePosixPath(item.filename)
        mode = item.external_attr >> 16
        if item.filename in names or name.is_absolute() or '..' in name.parts or '\\' in item.filename or stat.S_ISLNK(mode):
            raise SystemExit('Unsafe source archive entry')
        names.add(item.filename)
    for item in archive.infolist():
        output = root.joinpath(*pathlib.PurePosixPath(item.filename).parts)
        if item.is_dir():
            output.mkdir(parents=True, exist_ok=True)
        else:
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_bytes(archive.read(item))
PY
  then rm -f -- "$temporary"; return 1; fi
  rm -f -- "$temporary"
}

# Parse metadata as data. Never source/eval os-release (including in test fixtures).
detect_distro() {
  local file=${1:-/etc/os-release} line key value id='' like='' candidate
  [[ -r "$file" ]] || fail 'Cannot read /etc/os-release.'
  while IFS= read -r line || [[ -n "$line" ]]; do
    key=${line%%=*}; value=${line#*=}
    case "$key" in ID|ID_LIKE)
      value=${value#\"}; value=${value%\"}; value=${value#\'}; value=${value%\'}
      [[ "$value" =~ ^[a-zA-Z0-9_.\ -]+$ ]] || continue
      if [[ "$key" == ID ]]; then id=${value,,}; else like=${value,,}; fi
    esac
  done < "$file"
  for candidate in "$id" $like; do
    case "$candidate" in debian|ubuntu|linuxmint|pop|neon) printf 'debian\n'; return;; arch|manjaro|endeavouros|garuda) printf 'arch\n'; return;; esac
  done
  fail 'This installer supports Debian/Ubuntu and Arch families. Install the documented build dependencies manually on other distributions.'
}
privileged() {
  if (( EUID == 0 )); then "$@"
  elif command -v sudo >/dev/null; then sudo -- "$@"
  elif command -v doas >/dev/null; then doas "$@"
  else fail 'sudo/doas is unavailable. Ask your administrator to install the listed packages, then retry.'; fi
}
install_packages() {
  local family=$1 purpose=${2:-build}
  local -a packages
  case "$family:$purpose" in
    debian:build) packages=(build-essential curl ca-certificates python3 xz-utils pkg-config poppler-utils);;
    arch:build) packages=(base-devel curl ca-certificates python xz pkgconf poppler);;
    arch:browser) packages=(chromium);;
    *) fail 'Unsupported package installation plan'; return 1;;
  esac
  log "Required $purpose packages: ${packages[*]}"
  confirm 'Install these system packages? Administrator authentication may be requested.' || fail 'Installation declined. Existing configuration and data have not been removed.'
  if [[ "$family" == debian ]]; then
    privileged apt-get update
    privileged apt-get install -y "${packages[@]}"
  else
    # Deliberately no -Sy or full-system upgrade on Arch.
    privileged pacman -S --needed --noconfirm "${packages[@]}"
  fi
}
ensure_build_dependencies() {
  local command missing=0
  for command in gcc g++ make curl python3 xz pkg-config pdftotext; do command -v "$command" >/dev/null || missing=1; done
  (( missing == 0 )) || install_packages "$(detect_distro)" build
}
download() { curl --fail --location --silent --show-error --proto '=https' --tlsv1.2 "$1" --output "$2"; }
ensure_rust() {
  if command -v rustup >/dev/null && rustup run stable cargo --version >/dev/null 2>&1; then return; fi
  confirm 'Install the user-local Rust stable toolchain from rustup.rs? (No system Rust packages are changed.)' || fail 'Rust stable is required to build the bundled source.'
  if command -v rustup >/dev/null; then rustup toolchain install stable --profile minimal
  else
    local script
    script=$(mktemp)
    download https://sh.rustup.rs "$script" || { rm -f -- "$script"; return 1; }
    sh "$script" -y --profile minimal --default-toolchain stable --no-modify-path
    rm -f -- "$script"
  fi
  rustup run stable cargo --version >/dev/null
}

copy_launcher() {
  if [[ "$GH_LAUNCHER_PATH" != "$GH_INSTALLED_LAUNCHER" ]]; then
    install -m 700 -- "$GH_LAUNCHER_PATH" "$GH_INSTALLED_LAUNCHER.new"
    mv -f -- "$GH_INSTALLED_LAUNCHER.new" "$GH_INSTALLED_LAUNCHER"
  fi
}
ready() { [[ -x "$GH_BINARY" && -f "$GH_INSTALL_ROOT/built.sha256" && "$(cat "$GH_INSTALL_ROOT/built.sha256")" == "$GH_BUNDLE_SHA256" && -f "$GH_RUNTIME/Cargo.toml" && -f "$GH_CONFIG_FILE" ]]; }
require_ready() { ready || fail 'This bundle is not installed/configured. Run the launcher normally or with setup first; unattended modes never install dependencies.'; }
ensure_install() {
  mkdir -p -- "$GH_INSTALL_ROOT/bin" "$GH_INSTALL_ROOT/sources" "$GH_CACHE_ROOT" "$GH_INSTALL_ROOT/tools"
  if [[ -x "$GH_BINARY" && -f "$GH_INSTALL_ROOT/built.sha256" && "$(cat "$GH_INSTALL_ROOT/built.sha256")" == "$GH_BUNDLE_SHA256" && -f "$GH_RUNTIME/Cargo.toml" ]]; then copy_launcher; return; fi
  verify_bundle
  mkdir "$GH_INSTALL_ROOT/.install-lock" 2>/dev/null || fail 'Another installation is in progress. Retry when it finishes (a crashed installation may leave .install-lock).'
  local staging="$GH_INSTALL_ROOT/sources/.extract-$$"
  (
    trap 'rm -rf -- "$staging"; rmdir "$GH_INSTALL_ROOT/.install-lock" 2>/dev/null || true' EXIT
    ensure_build_dependencies
    ensure_rust
    mkdir -p -- "$staging"
    extract_source "$staging"
    if [[ ! -d "$GH_SOURCE" ]]; then mv -- "$staging" "$GH_SOURCE"; else rm -rf -- "$staging"; fi
    log 'Building get-hired from the embedded, checksummed source (first build may take several minutes).'
    rustup run stable cargo build --locked --release --bin get-hired --manifest-path "$GH_SOURCE/Cargo.toml" --target-dir "$GH_CACHE_ROOT/target"
    install -m 700 -- "$GH_CACHE_ROOT/target/release/get-hired" "$GH_BINARY.new"
    ln -s -- "$GH_SOURCE" "$GH_INSTALL_ROOT/.runtime-$$"
    mv -Tf -- "$GH_INSTALL_ROOT/.runtime-$$" "$GH_RUNTIME"
    mv -f -- "$GH_BINARY.new" "$GH_BINARY"
    copy_launcher
    printf '%s\n' "$GH_BUNDLE_SHA256" > "$GH_INSTALL_ROOT/built.sha256.new"
    mv -f -- "$GH_INSTALL_ROOT/built.sha256.new" "$GH_INSTALL_ROOT/built.sha256"
  )
}
initialize_config() {
  mkdir -p -- "$GH_DATA_ROOT" "$(dirname "$GH_CONFIG_FILE")"
  if [[ ! -f "$GH_CONFIG_FILE" ]]; then
    GET_HIRED__DATABASE_PATH="$GH_DATA_ROOT/get-hired.db" GET_HIRED__DATA_DIR="$GH_DATA_ROOT" \
    GET_HIRED__APPLY__SCREENSHOTS_DIR="$GH_DATA_ROOT/screenshots" \
    GET_HIRED__APPLY__SIDECAR_SCRIPT="$GH_RUNTIME/sidecar/playwright/index.mjs" \
      "$GH_BINARY" --config "$GH_CONFIG_FILE" --log-level warn init --quiet
  fi
}
native() { "$GH_BINARY" --config "$GH_CONFIG_FILE" "$@"; }

node_usable() { command -v node >/dev/null && node -e 'process.exit(Number(process.versions.node.split(".")[0]) >= 20 ? 0 : 1)' >/dev/null 2>&1 && command -v npm >/dev/null; }
ensure_node() {
  node_usable && return
  confirm 'Download an official user-local Node.js 22 runtime (verified against SHASUMS256.txt)?' || fail 'Node.js >=20 and npm are required for browser applications.'
  local arch version_archive='' expected='' sum name temp directory
  case "$(uname -m)" in x86_64) arch=x64;; aarch64|arm64) arch=arm64;; *) fail 'Portable Node installation supports x86_64/aarch64. Install Node >=20 and npm manually.'; return 1;; esac
  temp=$(mktemp -d "$GH_INSTALL_ROOT/tools/.node-XXXXXX")
  (
    trap 'rm -rf -- "$temp"' EXIT
    download https://nodejs.org/dist/latest-v22.x/SHASUMS256.txt "$temp/SHASUMS256.txt"
    while read -r sum name; do
      if [[ "$name" =~ ^node-v22\.[0-9]+\.[0-9]+-linux-$arch\.tar\.xz$ && "$sum" =~ ^[a-f0-9]{64}$ ]]; then version_archive=$name; expected=$sum; break; fi
    done < "$temp/SHASUMS256.txt"
    [[ -n "$version_archive" ]] || fail 'Node checksum manifest has no supported Node 22 build.'
    download "https://nodejs.org/dist/latest-v22.x/$version_archive" "$temp/node.tar.xz"
    read -r sum _ < <(sha256sum "$temp/node.tar.xz")
    [[ "$sum" == "$expected" ]] || fail 'Node archive checksum mismatch; refusing installation.'
    python3 - "$temp/node.tar.xz" <<'PY'
import pathlib, posixpath, sys, tarfile
with tarfile.open(sys.argv[1]) as archive:
    for item in archive:
        path = pathlib.PurePosixPath(item.name)
        if path.is_absolute() or '..' in path.parts or item.isdev():
            raise SystemExit('Unsafe Node archive')
        if item.issym() or item.islnk():
            target = posixpath.normpath(posixpath.join(posixpath.dirname(item.name), item.linkname))
            if target.startswith('../') or target.startswith('/'):
                raise SystemExit('Unsafe Node archive link')
PY
    tar --extract --xz --file "$temp/node.tar.xz" --directory "$temp" --no-same-owner --no-same-permissions
    directory=${version_archive%.tar.xz}
    if [[ ! -d "$GH_INSTALL_ROOT/tools/$directory" ]]; then mv -- "$temp/$directory" "$GH_INSTALL_ROOT/tools/$directory"; fi
    ln -s -- "$directory" "$GH_INSTALL_ROOT/tools/.node-link-$$"
    mv -Tf -- "$GH_INSTALL_ROOT/tools/.node-link-$$" "$GH_INSTALL_ROOT/tools/node"
  )
  hash -r
  node_usable || fail 'The downloaded Node runtime cannot run on this system; install a compatible Node >=20 manually.'
}
browser_probe() {
  node - "$GH_RUNTIME/sidecar/playwright/node_modules/playwright" <<'JS'
(async () => {const {chromium}=require(process.argv[2]);const browser=await chromium.launch({headless:true,args:['--disable-dev-shm-usage']});await browser.close();})().catch(()=>process.exit(1));
JS
}
ensure_browser() {
  [[ "$(native settings get apply.enabled)" == true ]] || return 0
  if [[ -f "$GH_INSTALL_ROOT/browser.sha256" && "$(cat "$GH_INSTALL_ROOT/browser.sha256")" == "$GH_BUNDLE_SHA256" ]] && node_usable && browser_probe >/dev/null 2>&1; then return; fi
  confirm 'Install browser support for approved applications (Node/npm and Playwright Chromium)?' || fail 'Browser support declined. Disable apply.enabled in /settings, or rerun setup before using applications.'
  ensure_node
  (cd "$GH_RUNTIME/sidecar/playwright" && npm ci --no-audit --no-fund)
  node "$GH_RUNTIME/sidecar/playwright/node_modules/playwright/cli.js" install chromium
  if ! browser_probe >/dev/null 2>&1; then
    case "$(detect_distro)" in
      debian)
        confirm 'Install Chromium system libraries using Playwright install-deps (administrator access)?' || fail 'Chromium dependencies are required; browser automation has not been enabled.'
        privileged env "PATH=$PATH" "$(command -v node)" "$GH_RUNTIME/sidecar/playwright/node_modules/playwright/cli.js" install-deps chromium;;
      arch) install_packages arch browser;;
    esac
    browser_probe || fail 'Chromium still cannot start. Inspect missing system dependencies; other agent features remain configured.'
  fi
  printf '%s\n' "$GH_BUNDLE_SHA256" > "$GH_INSTALL_ROOT/browser.sha256.new"
  mv -f -- "$GH_INSTALL_ROOT/browser.sha256.new" "$GH_INSTALL_ROOT/browser.sha256"
}

ensure_optional_ollama() {
  command -v ollama >/dev/null && return
  confirm 'Optionally install Ollama using its official Linux installer (may request sudo)? Skip for hosted APIs.' || return 0
  local script
  script=$(mktemp)
  download https://ollama.com/install.sh "$script" || { rm -f -- "$script"; return 1; }
  sh "$script"
  rm -f -- "$script"
  hash -r
}
start_ollama_endpoint() {
  local endpoint=$1 bind=$2 pid count
  if curl --fail --silent --max-time 3 "$endpoint" >/dev/null 2>&1; then return; fi
  command -v ollama >/dev/null || fail 'Configured local Ollama is unavailable. Run setup to install it, or select a hosted provider in native settings.'
  mkdir -p -- "$GH_DATA_ROOT/logs"
  log "Starting an owned Ollama server at $bind (no models will be downloaded)."
  nohup env OLLAMA_HOST="$bind" ollama serve < /dev/null >> "$GH_DATA_ROOT/logs/ollama.log" 2>&1 &
  pid=$!; GH_OWNED_OLLAMA_PIDS+=("$pid")
  for ((count=0;count<30;count++)); do
    curl --fail --silent --max-time 2 "$endpoint" >/dev/null 2>&1 && return
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
  done
  fail "Local Ollama did not become ready; inspect $GH_DATA_ROOT/logs/ollama.log."
}
start_configured_ollama() {
  local settings endpoints endpoint bind
  settings=$(native settings show)
  endpoints=$(printf '%s' "$settings" | python3 -c '
import json,sys,urllib.parse
config=json.load(sys.stdin); seen=set()
for role in ("scoring_llm","drafting_llm","embedding_llm"):
    model=config.get(role,{})
    if model.get("provider")!="ollama": continue
    url=urllib.parse.urlsplit(model.get("base_url") or "http://localhost:11434/v1")
    if url.scheme!="http" or url.hostname not in ("localhost","127.0.0.1","::1") or url.username or url.password: continue
    try: port=url.port or 11434
    except ValueError: continue
    if port in seen: continue
    seen.add(port); host="[::1]" if url.hostname=="::1" else "127.0.0.1"
    print("http://%s:%s/api/tags\t%s:%s" % (host,port,host,port))
')
  while IFS=$'\t' read -r endpoint bind; do [[ -z "$endpoint" ]] || start_ollama_endpoint "$endpoint" "$bind"; done <<< "$endpoints"
}
stop_owned_ollama() {
  local pid
  for pid in "${GH_OWNED_OLLAMA_PIDS[@]}"; do kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; done
  GH_OWNED_OLLAMA_PIDS=()
}
cleanup() { if [[ "${GH_MODE:-}" == serve ]]; then stop_owned_ollama; fi; }
forward_stop() {
  GH_STOP_REQUESTED=1
  [[ -z "$GH_AGENT_PID" ]] || kill -TERM "$GH_AGENT_PID" 2>/dev/null || true
}
serve_worker() {
  require_ready
  # No dependency installers, setup prompts, or model pulls are reachable here.
  start_configured_ollama
  "$GH_BINARY" --config "$GH_CONFIG_FILE" serve --foreground "$@" & GH_AGENT_PID=$!
  trap forward_stop TERM INT
  local status=0
  wait "$GH_AGENT_PID" || status=$?
  if (( GH_STOP_REQUESTED )); then wait "$GH_AGENT_PID" 2>/dev/null || true; status=0; fi
  GH_AGENT_PID=''
  return "$status"
}

user_systemd() { command -v systemctl >/dev/null && systemctl --user show-environment >/dev/null 2>&1; }
systemd_quote() {
  local text=$1
  [[ "$text" != *$'\n'* && "$text" != *$'\r'* ]] || fail 'Service paths cannot contain line breaks.'
  text=${text//\\/\\\\}; text=${text//\"/\\\"}; text=${text//%/%%}
  printf '"%s"' "$text"
}
write_service() {
  local executable=$GH_INSTALLED_LAUNCHER
  executable=${executable//\$/\$\$}
  mkdir -p -- "$GH_UNIT_DIR"
  local temporary="$GH_UNIT_FILE.new"
  {
    printf '[Unit]\nDescription=get-hired always-on career agent\nAfter=network-online.target\nWants=network-online.target\nStartLimitIntervalSec=0\n\n[Service]\nType=simple\n'
    printf 'WorkingDirectory=%s\n' "$(systemd_quote "$GH_RUNTIME")"
    printf 'ExecStart=%s serve\n' "$(systemd_quote "$executable")"
    printf 'Environment=%s\n' "$(systemd_quote "GET_HIRED_INSTALL_ROOT=$GH_INSTALL_ROOT")"
    printf 'Environment=%s\n' "$(systemd_quote "GET_HIRED_DATA_ROOT=$GH_DATA_ROOT")"
    printf 'Environment=%s\n' "$(systemd_quote "GET_HIRED_CONFIG=$GH_CONFIG_FILE")"
    printf 'Environment=%s\n' "$(systemd_quote "PATH=$PATH")"
    printf 'Restart=always\nRestartSec=10\nTimeoutStopSec=75\nKillMode=control-group\nUMask=0077\n\n[Install]\nWantedBy=default.target\n'
  } > "$temporary"
  chmod 600 -- "$temporary"
  mv -f -- "$temporary" "$GH_UNIT_FILE"
}
start_service() {
  require_ready
  if ! user_systemd; then log 'No systemd user manager is available. Running in the foreground instead; keep this terminal open or provide your own supervisor.'; serve_worker "$@"; return; fi
  write_service
  systemctl --user daemon-reload
  systemctl --user enable get-hired.service
  systemctl --user restart get-hired.service
  systemctl --user --no-pager status get-hired.service
}
stop_service() {
  user_systemd || fail 'No systemd user manager is available. Stop foreground serve with Ctrl+C.'
  systemctl --user stop get-hired.service
}
service_status() {
  user_systemd || fail 'No systemd user manager is available. Foreground serve is an alternative.'
  systemctl --user --no-pager status get-hired.service
}
offer_background() {
  if user_systemd; then
    if confirm 'Start/restart the always-on get-hired user service now?'; then
      stop_owned_ollama # Let the service own any required local model server.
      start_service
      if command -v loginctl >/dev/null && confirm 'Keep the user service running after logout (enable-linger; may need administrator authentication)?'; then
        privileged loginctl enable-linger "$(id -un)"
      fi
    fi
  else log 'No user systemd manager detected. Foreground fallback: run this launcher with serve in a persistent terminal.'; fi
}
setup_native() {
  case "${1:-all}" in all|models|model) ensure_optional_ollama;; esac
  case "${1:-all}" in
    all|models|model|menu)
      if command -v ollama >/dev/null && confirm 'Start local Ollama at localhost:11434 for model setup if it is not already running?'; then start_ollama_endpoint http://127.0.0.1:11434/api/tags 127.0.0.1:11434; fi;;
  esac
  native --log-level warn setup "$@"
  if [[ "${1:-all}" == all ]]; then
    ensure_browser
    if [[ ! -f "$GH_CONFIGURED" ]]; then
      printf 'configured\n' > "$GH_CONFIGURED"
      offer_background
    fi
  fi
}
open_chat() {
  if [[ " $* " != *' --faux '* ]] && command -v ollama >/dev/null; then
    start_configured_ollama || log 'Open /setup to review your model connection.'
  fi
  native chat "$@"
}
console() {
  ensure_install
  initialize_config
  open_chat "$@"
}
menu() {
  local choice
  ensure_install; initialize_config
  while true; do
    printf '\nget-hired\n  1 Console\n  2 Setup/settings\n  3 Models\n  4 Link Telegram\n  5 Start background service\n  6 Stop service\n  7 Service status\n  8 Dashboard\n  0 Exit\nChoice: ' >&2
    IFS= read -r choice || return 0
    case "$choice" in
      1) open_chat;;
      2) setup_native menu;;
      3) start_configured_ollama; native model;;
      4) native link telegram;;
      5) stop_owned_ollama; start_service;;
      6) stop_service;;
      7) service_status;;
      8) native dashboard;;
      0|q|quit|exit) return 0;;
      *) log 'Choose 0–8.';;
    esac
  done
}
main() {
  local mode=${1:-console}
  GH_MODE=$mode
  if (($#)); then shift; fi
  case "$mode" in help|-h|--help) show_help; return;; verify-bundle) verify_bundle; return;; esac
  initialize_paths
  trap cleanup EXIT
  case "$mode" in
    serve) serve_worker "$@";;
    start) start_service "$@";;
    stop) stop_service;;
    status) service_status;;
    console|chat|tui) console "$@";;
    dashboard) ensure_install; initialize_config; native dashboard "$@";;
    menu) menu;;
    setup) ensure_install; initialize_config; setup_native "$@";;
    browser) ensure_install; initialize_config; ensure_browser;;
    models|model) ensure_install; initialize_config; start_configured_ollama; native model "$@";;
    link|unlink|settings) ensure_install; initialize_config; native "$mode" "$@";;
    *) fail 'Unknown launcher mode. Use help to see available commands.'; return 2;;
  esac
}

# Safe test entry point: sourcing the template only defines functions, performs no installs.
if [[ "${GET_HIRED_LAUNCHER_LIBRARY_ONLY:-0}" == 1 ]]; then
  return 0 2>/dev/null || exit 0
fi
main "$@"
exit $?
