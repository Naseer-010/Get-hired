#!/usr/bin/env python3
"""Build the one-file Windows launcher with a deterministic, source-only bundle."""
import argparse
import base64
import hashlib
import io
from pathlib import Path
import zipfile

ROOT = Path(__file__).resolve().parent.parent


def source_files(root: Path):
    names = ['Cargo.toml', 'Cargo.lock', 'config.example.toml', 'LICENSE', 'NOTICE']
    for name in names:
        yield root / name
    for path in sorted((root / 'crates').rglob('*')):
        relative = path.relative_to(root / 'crates')
        allowed = (len(relative.parts) == 2 and path.name == 'Cargo.toml') or (len(relative.parts) > 2 and relative.parts[1] in ('src', 'tests', 'migrations') and path.suffix in ('.rs', '.sql'))
        if path.is_file() and allowed:
            yield path
    for name in ['index.mjs', 'package.json', 'package-lock.json']:
        yield root / 'sidecar' / 'playwright' / name


def source_archive(root: Path = ROOT) -> bytes:
    """The shared source-only ZIP carried by every platform launcher."""
    stream = io.BytesIO()
    with zipfile.ZipFile(stream, 'w', compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for path in source_files(root):
            relative = path.relative_to(root).as_posix()
            info = zipfile.ZipInfo(relative, (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o100644 << 16
            archive.writestr(info, path.read_bytes())
    return stream.getvalue()


def build(root: Path = ROOT) -> bytes:
    bundle = source_archive(root)
    digest = hashlib.sha256(bundle).hexdigest()
    version = 'bundle-' + digest[:12]
    bootstrap = (root / 'deploy/windows/bootstrap.cmd').read_text()
    powershell = (root / 'deploy/windows/launcher.ps1').read_text()
    powershell = powershell.replace('@@BUNDLE_SHA256@@', digest).replace('@@SOURCE_VERSION@@', version)
    encoded = base64.b64encode(bundle).decode('ascii')
    body = bootstrap + powershell + '\n#==GET_HIRED_SOURCE_ZIP==\n'
    body += '\n'.join(encoded[i:i + 120] for i in range(0, len(encoded), 120)) + '\n'
    return body.replace('\r\n', '\n').replace('\n', '\r\n').encode('ascii')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=ROOT / 'dist' / 'Get-Hired-Windows.cmd')
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    result = build()
    if args.check:
        if not args.output.exists() or args.output.read_bytes() != result:
            raise SystemExit('Windows launcher is stale; run python3 scripts/package_windows_launcher.py')
        print('PASS deterministic Windows launcher bundle')
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_bytes(result)
        print(f'Created {args.output} ({len(result):,} bytes)')


if __name__ == '__main__':
    main()
