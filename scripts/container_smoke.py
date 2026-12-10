#!/usr/bin/env python3
"""Validate the shipped image without credentials or external delivery."""
import argparse
from pathlib import Path
import subprocess
import time
import uuid

parser = argparse.ArgumentParser()
parser.add_argument('--image', default='get-hired:local')
parser.add_argument('--network', default='none', help='Use host if the Docker host cannot create network namespaces')
args = parser.parse_args()
prefix = 'get-hired-smoke-' + uuid.uuid4().hex[:12]
volumes = [prefix + '-data', prefix + '-config']
container = prefix + '-service'

def docker(*command, timeout=90, check=True):
    result = subprocess.run(['docker', *command], capture_output=True, text=True, timeout=timeout)
    if check and result.returncode:
        raise RuntimeError(f'Docker {command[0]} failed: {result.stdout[-2000:]} {result.stderr[-2000:]}')
    return result

common = ['--network', args.network, '-v', volumes[0] + ':/data', '-v', volumes[1] + ':/config',
          '-e', 'GET_HIRED__SCORING_LLM__PROVIDER=faux',
          '-e', 'GET_HIRED__DRAFTING_LLM__PROVIDER=faux',
          '-e', 'GET_HIRED__APPLY__ENABLED=false', '-e', 'GET_HIRED__LOG_LEVEL=warn']

def run(*command):
    return docker('run', '--rm', *common, args.image, *command).stdout

def ready():
    started = docker('inspect', '--format', '{{.State.StartedAt}}', container).stdout.strip()
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        state = docker('inspect', '--format', '{{.State.Running}}', container).stdout.strip()
        if state != 'true':
            raise RuntimeError('Service exited before readiness: ' + docker('logs', container).stdout)
        if 'Agent server running.' in docker('logs', '--since', started, container).stdout:
            return
        time.sleep(0.1)
    raise RuntimeError('Container service did not become ready')

try:
    for volume in volumes:
        docker('volume', 'create', volume)
    identity = docker('run', '--rm', '--network', args.network, '--entrypoint', 'id', args.image, '-u').stdout.strip()
    assert identity == '10001', 'The image must run as the dedicated non-root agent'
    run('config', 'generate', '-o', '/config/config.toml')
    run('profile', 'template', '-o', '/config/profile.json')
    run('profile', 'ingest', '/config/profile.json', '--faux', '--no-embed')
    run('run', '--faux', '--dry-run', '--send-digest')
    run('doctor')
    assert 'pending_approval' in run('drafts', 'list'), 'The packaged offline pass must prepare reviewable work'
    assert 'Profile:' in run('profile', 'show'), 'Profile must survive separate containers'
    docker('run', '-d', '--name', container, *common, args.image, 'serve', '--foreground', '--faux')
    ready()
    docker('stop', '--time', '20', container)
    assert docker('inspect', '--format', '{{.State.ExitCode}}', container).stdout.strip() == '0'
    docker('start', container)
    ready()
    docker('stop', '--time', '20', container)
    assert docker('inspect', '--format', '{{.State.ExitCode}}', container).stdout.strip() == '0'
    fixture = str(Path(__file__).resolve().parent.parent / 'sidecar/playwright/session.test.mjs')
    result = docker('run', '--rm', '--network', args.network, '--mount',
                    f'type=bind,src={fixture},dst=/app/sidecar/playwright/session.test.mjs,readonly',
                    '--entrypoint', 'node', args.image, '--test',
                    '/app/sidecar/playwright/session.test.mjs', timeout=150)
    assert '# fail 0' in result.stdout, result.stdout
    print('PASS non-root image onboarding, persistent volumes, offline drafts, service restart/SIGTERM, and real Chromium session/receipt fixtures')
finally:
    docker('rm', '--force', container, check=False)
    for volume in volumes:
        docker('volume', 'rm', volume, check=False)
