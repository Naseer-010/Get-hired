#!/usr/bin/env bash
set -euo pipefail
repo=""
config=""
while (($#)); do
  case "$1" in
    --repo) repo="${2:?Missing repository path}"; shift 2 ;;
    --config) config="${2:?Missing config path}"; shift 2 ;;
    *) echo 'Usage: deploy/install-service.sh --repo /absolute/checkout --config /absolute/config.toml' >&2; exit 2 ;;
  esac
done
[[ "$repo" = /* && "$config" = /* ]] || { echo 'Both paths must be absolute.' >&2; exit 2; }
[[ -x "$repo/target/release/get-hired" && -f "$config" ]] || { echo 'Build the release binary and create your config first.' >&2; exit 2; }
# Quote for systemd's command parser, not for a shell.
python3 - "$repo" "$config" <<'PY'
import os, pathlib, sys
repo, config = sys.argv[1:]
if any('\n' in p or '\r' in p for p in (repo, config)):
    raise SystemExit('Service paths cannot contain line breaks')
def quote(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"').replace('%', '%%') + '"'
text = pathlib.Path(repo, 'deploy/get-hired.service').read_text()
text = text.replace('WorkingDirectory=@REPO@', 'WorkingDirectory=' + repo.replace('%', '%%'))
text = text.replace('@REPO@/target/release/get-hired', quote(repo + '/target/release/get-hired'))
text = text.replace('@REPO@', quote(repo)).replace('@CONFIG@', quote(config))
root = pathlib.Path(os.environ.get('XDG_CONFIG_HOME', str(pathlib.Path.home()/'.config')), 'systemd/user')
root.mkdir(parents=True, exist_ok=True)
(root/'get-hired.service').write_text(text)
PY
systemctl --user daemon-reload
systemctl --user enable --now get-hired.service
systemctl --user --no-pager status get-hired.service
echo 'For operation after logout: loginctl enable-linger "$USER" (may need administrator rights).'
