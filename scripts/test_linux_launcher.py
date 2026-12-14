#!/usr/bin/env python3
"""Offline Linux launcher checks; no packages, services, models or network are used."""
import base64
import hashlib
import io
import os
from pathlib import Path
import re
import subprocess
import select
import signal
import time
import tempfile
import unittest
import zipfile

from package_linux_launcher import ROOT, build
from package_windows_launcher import source_archive

TEMPLATE = ROOT / 'deploy/linux/launcher.sh'
BINARY = Path(os.environ.get('GET_HIRED_TEST_BINARY', ROOT / 'target/debug/get-hired')).resolve()


class LinuxLauncherTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='get hired linux λ ')
        self.root = Path(self.temp.name)
        self.env = {**os.environ, 'GET_HIRED_LAUNCHER_LIBRARY_ONLY': '1',
                    'GH_TEST_TEMPLATE': str(TEMPLATE), 'HOME': str(self.root),
                    'XDG_DATA_HOME': str(self.root / 'data'),
                    'XDG_CONFIG_HOME': str(self.root / 'config'),
                    'XDG_CACHE_HOME': str(self.root / 'cache')}
        for key in ('GET_HIRED_INSTALL_ROOT', 'GET_HIRED_CONFIG', 'GET_HIRED_DATA_ROOT'):
            self.env.pop(key, None)

    def tearDown(self):
        self.temp.cleanup()

    def shell(self, code, *, check=True):
        result = subprocess.run(['bash', '-c', 'source "$GH_TEST_TEMPLATE"\ninitialize_paths\n' + code],
                                env=self.env, text=True, capture_output=True, timeout=15)
        if check:
            self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
        return result

    def test_generated_bundle_is_current_shared_source_and_deterministic(self):
        data = build()
        self.assertEqual(data, build())
        self.assertEqual((ROOT / 'Get-Hired-Linux.run').read_bytes(), data)
        script = data.decode()
        payload = base64.b64decode(script.split('\n#==GET_HIRED_SOURCE_ZIP==\n')[1])
        digest = re.search(r"GH_BUNDLE_SHA256='([a-f0-9]{64})'", script).group(1)
        self.assertEqual(hashlib.sha256(payload).hexdigest(), digest)
        self.assertEqual(payload, source_archive())
        with zipfile.ZipFile(io.BytesIO(payload)) as archive:
            for name in archive.namelist():
                self.assertNotIn('node_modules', name)
                self.assertNotIn('target/', name)
                self.assertNotIn('.env', name)
                self.assertEqual(archive.read(name), (ROOT / name).read_bytes())

    def test_help_verify_and_extraction_require_no_installation(self):
        launcher = ROOT / 'Get-Hired-Linux.run'
        env = {**self.env, 'GET_HIRED_LAUNCHER_LIBRARY_ONLY': '0'}
        for mode in ('help', 'verify-bundle'):
            result = subprocess.run(['bash', str(launcher), mode], env=env, capture_output=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((self.root / 'data').exists())
        self.env['GH_TEST_LAUNCHER'] = str(launcher)
        result = self.shell('GH_LAUNCHER_PATH="$GH_TEST_LAUNCHER"\nGH_BUNDLE_SHA256="$(awk -F "\\047" "/^GH_BUNDLE_SHA256=/ {print \\$2; exit}" "$GH_LAUNCHER_PATH")"\nextract_source "$HOME/source"')
        self.assertTrue((self.root / 'source/Cargo.lock').is_file(), result.stderr)

    def test_corrupt_payload_is_rejected_without_installation(self):
        text = build().decode()
        header, payload = text.split('\n#==GET_HIRED_SOURCE_ZIP==\n')
        corrupt = self.root / 'broken.run'
        corrupt.write_text(header + '\n#==GET_HIRED_SOURCE_ZIP==\n' + ('A' if payload[0] != 'A' else 'B') + payload[1:])
        env = {**self.env, 'GET_HIRED_LAUNCHER_LIBRARY_ONLY': '0'}
        result = subprocess.run(['bash', str(corrupt), 'verify-bundle'], env=env, capture_output=True, timeout=10)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.root / 'data').exists())

    def test_distro_metadata_is_data_and_derivatives_are_supported(self):
        for content, family in [('ID=ubuntu\nID_LIKE=debian\n', 'debian'),
                                ('ID=derivative\nID_LIKE="arch linux"\n', 'arch'),
                                ('ID=linuxmint\n', 'debian'), ('ID=endeavouros\n', 'arch')]:
            fixture = self.root / 'os-release'
            fixture.write_text(content)
            result = self.shell('detect_distro "$HOME/os-release"')
            self.assertEqual(result.stdout.strip(), family)
        (self.root / 'os-release').write_text('ID="$(touch ' + str(self.root / 'executed') + ')"\n')
        self.assertNotEqual(self.shell('detect_distro "$HOME/os-release"', check=False).returncode, 0)
        self.assertFalse((self.root / 'executed').exists())

    def test_package_plans_are_mocked_and_arch_never_refreshes_partial_database(self):
        prefix = 'confirm() { return 0; }\nprivileged() { printf "%s\\n" "$*"; }\n'
        debian = self.shell(prefix + 'install_packages debian build').stdout
        self.assertIn('apt-get update', debian)
        self.assertIn('poppler-utils', debian)
        arch = self.shell(prefix + 'install_packages arch build\ninstall_packages arch browser').stdout
        self.assertIn('pacman -S --needed --noconfirm base-devel', arch)
        self.assertIn('pacman -S --needed --noconfirm chromium', arch)
        self.assertNotIn('-Sy', arch)
        declined = self.shell('confirm() { return 1; }\nprivileged() { touch "$HOME/installed"; }\ninstall_packages arch build', check=False)
        self.assertNotEqual(declined.returncode, 0)
        self.assertFalse((self.root / 'installed').exists())

    def test_failed_build_retains_previous_binary_and_releases_lock(self):
        result = self.shell('''
GH_BUNDLE_SHA256=fixture
verify_bundle() { :; }
ensure_build_dependencies() { :; }
ensure_rust() { :; }
extract_source() { touch "$1/Cargo.toml"; }
rustup() { return 17; }
mkdir -p "$GH_INSTALL_ROOT/bin"
printf 'prior binary' > "$GH_BINARY"
printf 'prior hash' > "$GH_INSTALL_ROOT/built.sha256"
ensure_install
''', check=False)
        self.assertNotEqual(result.returncode, 0)
        install = self.root / 'data/get-hired/launcher'
        self.assertEqual((install / 'bin/get-hired').read_text(), 'prior binary')
        self.assertEqual((install / 'built.sha256').read_text(), 'prior hash')
        self.assertFalse((install / '.install-lock').exists())
        self.assertFalse((install / 'runtime').exists())

    def test_serve_never_bootstraps_and_passes_native_arguments(self):
        result = self.shell('''
require_ready() { :; }
start_configured_ollama() { :; }
ensure_install() { touch "$HOME/unexpected-install"; return 99; }
GH_BINARY="$HOME/native-fixture"
printf '#!/bin/bash\nprintf "%%s\\n" "$*"\n' > "$GH_BINARY"
chmod +x "$GH_BINARY"
serve_worker --faux
''')
        self.assertIn('serve --foreground --faux', result.stdout)
        self.assertFalse((self.root / 'unexpected-install').exists())
        result = self.shell('serve_worker --faux', check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.root / 'data').exists())

    def test_chat_and_dashboard_open_without_running_setup(self):
        commands = '''
ensure_install() { :; }
initialize_config() { :; }
setup_native() { return 99; }
ensure_browser() { return 98; }
native() { printf '%s\n' "$*"; }
'''
        for mode, native_command in [('tui', 'chat'), ('dashboard', 'dashboard')]:
            with self.subTest(mode=mode):
                result = self.shell(commands + f'main {mode} --faux')
                self.assertEqual(result.stdout.strip(), f'{native_command} --faux')

    @unittest.skipUnless(BINARY.is_file(), 'build the native CLI to test resume import')
    def test_resume_wizard_recovers_from_empty_openrouter_replies(self):
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
        import json
        import threading

        requests = []
        replies = iter([
            ('length', None),
            ('stop', None),
            ('length', None),
            ('stop', '{"name":"Ada Lovelace","email":"ada@example.com","skills":["Rust"]}'),
        ])

        class Provider(BaseHTTPRequestHandler):
            def do_POST(self):
                requests.append(json.loads(self.rfile.read(int(self.headers['Content-Length']))))
                reason, content = next(replies)
                body = json.dumps({
                    'model': 'meta/muse-ember-1.1:free',
                    'choices': [{'message': {'role': 'assistant', 'content': content,
                                             'reasoning': 'Thinking' if reason == 'length' else None},
                                 'finish_reason': reason}],
                }).encode()
                self.send_response(200)
                self.send_header('Content-Type', 'application/json')
                self.send_header('Content-Length', str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_):
                pass

        resume = self.root / 'test resume.txt'
        resume.write_text('Ada Lovelace\nada@example.com\nRust engineer\n')
        config = self.root / 'config.toml'
        env = {**self.env, 'RUST_LOG': 'warn',
               'GET_HIRED__DATA_DIR': str(self.root / 'data'),
               'GET_HIRED__DATABASE_PATH': str(self.root / 'agent.db'),
               'GET_HIRED__DRAFTING_LLM__PROVIDER': 'openrouter',
               'GET_HIRED__DRAFTING_LLM__MODEL': 'meta/muse-ember-1.1:free',
               'GET_HIRED__DRAFTING_LLM__MAX_TOKENS': '2048',
               'GET_HIRED__DRAFTING_LLM__CONTEXT_WINDOW': '32768',
               'GET_HIRED__DRAFTING_LLM__API_KEY': 'synthetic-test-key'}
        with ThreadingHTTPServer(('127.0.0.1', 0), Provider) as server:
            env['GET_HIRED__DRAFTING_LLM__BASE_URL'] = f'http://127.0.0.1:{server.server_port}/v1'
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                result = subprocess.run(
                    [str(ROOT / 'target/debug/get-hired'), '--config', str(config), 'setup', 'profile'],
                    env=env, input=f'2\n{resume}\n2\n{resume}\n' + '\n' * 6,
                    text=True, capture_output=True, timeout=15)
            finally:
                server.shutdown()
                thread.join()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn('returned no text (finish reason: stop)', result.stderr)
        self.assertEqual([request['max_tokens'] for request in requests], [2048] * 4)
        self.assertEqual([request.get('reasoning') for request in requests],
                         [None, {'effort': 'low'}, None, {'effort': 'low'}])
        profile = json.loads((self.root / 'data/profile.json').read_text())
        self.assertEqual(profile['name'], 'Ada Lovelace')
        self.assertEqual(profile['skills'], ['Rust'])

    @unittest.skipUnless(BINARY.is_file(), 'build the native CLI to run launcher integration')
    def test_installed_console_and_foreground_shutdown_with_actual_faux_binary(self):
        import fcntl
        binary = BINARY
        install = self.root / 'data/get-hired/launcher'
        (install / 'bin').mkdir(parents=True)
        (install / 'bin/get-hired').symlink_to(binary)
        (install / 'runtime').symlink_to(ROOT, target_is_directory=True)
        digest = re.search(rb"GH_BUNDLE_SHA256='([a-f0-9]{64})'", build()).group(1).decode()
        (install / 'built.sha256').write_text(digest)
        config = self.root / 'config/get-hired/config.toml'
        env = {**self.env, 'GET_HIRED_LAUNCHER_LIBRARY_ONLY': '0', 'RUST_LOG': 'warn'}
        init_env = {**env, 'GET_HIRED__DATABASE_PATH': str(self.root / 'agent.db'),
                    'GET_HIRED__DATA_DIR': str(self.root / 'agent-data'),
                    'GET_HIRED__APPLY__ENABLED': 'false'}
        for role in ('SCORING', 'DRAFTING', 'EMBEDDING'):
            init_env['GET_HIRED__' + role + '_LLM__PROVIDER'] = 'faux'
        subprocess.run([str(binary), '--config', str(config), 'init'], env=init_env,
                       capture_output=True, check=True, timeout=15)
        subprocess.run([str(binary), '--config', str(config), 'profile', 'ingest',
                        str(self.root / 'agent-data/profile.json'), '--faux', '--no-embed'],
                       env=env, capture_output=True, check=True, timeout=15)
        checkpoint = hashlib.sha256(str(config).encode()).hexdigest()[:16]
        (install / ('configured-' + checkpoint)).write_text('configured')
        launcher = ['bash', str(ROOT / 'Get-Hired-Linux.run')]
        console = subprocess.run(launcher + ['console', '--faux'], env=env, text=True,
                                 input='/settings set safety.daily_email_cap 4\n/model drafting launcher-faux-model\n/links\n/quit\n',
                                 capture_output=True, timeout=15)
        self.assertEqual(console.returncode, 0, console.stdout + console.stderr)
        self.assertIn('Telegram:', console.stdout)
        self.assertIn('launcher-faux-model', config.read_text())
        self.assertNotIn('Error:', console.stdout)
        worker = subprocess.Popen(launcher + ['serve', '--faux'], env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        output = b''
        try:
            deadline = time.monotonic() + 15
            while b'Agent server running' not in output and time.monotonic() < deadline:
                readable, _, _ = select.select([worker.stdout], [], [], 0.2)
                if readable:
                    part = os.read(worker.stdout.fileno(), 65536)
                    if not part:
                        break
                    output += part
            self.assertIn(b'Agent server running', output)
            worker.send_signal(signal.SIGTERM)
            stdout, stderr = worker.communicate(timeout=15)
            self.assertEqual(worker.returncode, 0, (output + stdout + stderr).decode())
            self.assertIn(b'Agent server stopped', output + stdout)
            with open(str(self.root / 'agent.db') + '.serve.lock', 'a') as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        finally:
            if worker.poll() is None:
                worker.kill()
                worker.wait()
            worker.stdout.close()
            worker.stderr.close()

    def test_user_service_paths_are_escaped_and_settings_path_persists(self):
        self.env['GET_HIRED_INSTALL_ROOT'] = str(self.root / 'install $name %value')
        self.shell('write_service')
        unit = (self.root / 'config/systemd/user/get-hired.service').read_text()
        self.assertIn('$$name %%value/Get-Hired-Linux.run" serve', unit)
        self.assertIn('GET_HIRED_CONFIG=', unit)
        self.assertIn('Restart=always', unit)
        self.assertIn('TimeoutStopSec=75', unit)
        self.assertIn('UMask=0077', unit)
        self.assertEqual((self.root / 'config/systemd/user/get-hired.service').stat().st_mode & 0o777, 0o600)
        self.assertNotEqual(self.shell('systemd_quote $\'bad\\npath\'', check=False).returncode, 0)


if __name__ == '__main__':
    unittest.main()
