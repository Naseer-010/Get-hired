#!/usr/bin/env python3
"""Exercise onboarding and supervised service lifecycle without credentials/network actions."""
import argparse
import json
import os
from pathlib import Path
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time

parser = argparse.ArgumentParser()
parser.add_argument('--binary', default='target/debug/get-hired')
args = parser.parse_args()
binary = str(Path(args.binary).resolve())
with tempfile.TemporaryDirectory(prefix='get-hired-smoke-') as directory:
    root = Path(directory)
    env = {k: v for k, v in os.environ.items() if not k.startswith('GET_HIRED')}
    env.update(XDG_CONFIG_HOME=str(root/'config'), XDG_DATA_HOME=str(root/'data'), RUST_LOG='warn')
    env.update(GET_HIRED__SCORING_LLM__PROVIDER='faux', GET_HIRED__DRAFTING_LLM__PROVIDER='faux')
    def run(*args):
        result = subprocess.run([binary, *args], env=env, text=True, capture_output=True, timeout=60)
        if result.returncode:
            raise RuntimeError(f'Command {args} failed: {result.stdout[-1600:]} {result.stderr[-1600:]}')
        return result.stdout
    run('init')
    profile = root/'profile.json'
    run('profile', 'template', '-o', str(profile))
    run('profile', 'ingest', str(profile), '--faux', '--no-embed')
    run('--dry-run', 'run', '--faux', '--send-digest')
    run('doctor')
    run('status')
    run('profile', 'history')
    run('suggestions')
    database = root/'data/get-hired/get-hired.db'
    with sqlite3.connect(database) as db:
        assert db.execute('SELECT count(*) FROM opportunities').fetchone()[0] == 3
        draft = db.execute("SELECT id FROM drafts WHERE status='pending_approval' LIMIT 1").fetchone()
        assert draft, 'Offline walkthrough must produce a reviewable draft'
    if sys.platform == 'linux':
        from dashboard_smoke import check_dashboard
        check_dashboard(binary, env, database)
    run('drafts', 'approve', draft[0], '--faux')
    with sqlite3.connect(database) as db:
        assert db.execute('SELECT status FROM drafts WHERE id=?', draft).fetchone()[0] == 'pending_approval'
        assert db.execute('SELECT count(*) FROM sent_messages').fetchone()[0] == 0
    # Documented double-underscore environment overrides must take effect.
    env['GET_HIRED__SOURCES__YC_ENABLED'] = 'false'
    assert 'false' in run('config', 'show').lower()
    log = root/'serve.log'
    with log.open('w') as output:
        process = subprocess.Popen([binary, 'serve', '--foreground', '--faux'], env=env, stdout=output, stderr=output)
        try:
            deadline = time.monotonic() + 20
            while 'Agent server running.' not in log.read_text():
                assert process.poll() is None, log.read_text()
                assert time.monotonic() < deadline, 'Service failed to become ready'
                time.sleep(0.1)
            duplicate = subprocess.run([binary, 'serve', '--foreground', '--faux'], env=env, capture_output=True, text=True, timeout=10)
            assert duplicate.returncode != 0 and 'already' in duplicate.stderr.lower(), duplicate.stderr
            process.send_signal(signal.SIGTERM)
            assert process.wait(timeout=20) == 0, log.read_text()
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    print('PASS isolated onboarding, offline pipeline/draft, dry-run approval, config overrides, service readiness, duplicate-instance lock, and SIGTERM shutdown')
