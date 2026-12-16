#!/usr/bin/env python3
"""Build the source-bundled, deterministic one-file Linux launcher."""
import argparse
import base64
import hashlib
from pathlib import Path

from package_windows_launcher import ROOT, source_archive


def build(root: Path = ROOT) -> bytes:
    source = source_archive(root)
    digest = hashlib.sha256(source).hexdigest()
    template = (root / 'deploy/linux/launcher.sh').read_text(encoding='utf-8')
    script = template.replace('@@BUNDLE_SHA256@@', digest).replace('@@SOURCE_VERSION@@', 'bundle-' + digest[:12])
    payload = base64.b64encode(source).decode('ascii')
    script += '\n#==GET_HIRED_SOURCE_ZIP==\n' + '\n'.join(payload[i:i + 120] for i in range(0, len(payload), 120)) + '\n'
    return script.encode('utf-8')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=ROOT / 'dist' / 'Get-Hired-Linux.run')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    result = build()
    if args.check:
        if not args.output.exists() or args.output.read_bytes() != result:
            raise SystemExit('Linux launcher is stale; run python3 scripts/package_linux_launcher.py')
        print('PASS deterministic Linux launcher bundle')
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_bytes(result)
        args.output.chmod(0o755)
        print(f'Created {args.output} ({len(result):,} bytes)')


if __name__ == '__main__':
    main()
