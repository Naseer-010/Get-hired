#!/usr/bin/env python3
"""Package a release binary for direct download, npm, and pip."""

import argparse
import base64
import csv
from dataclasses import dataclass
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import stat
import struct
import tarfile
import zipfile


ROOT = Path(__file__).resolve().parents[1]
NAME = "get-hired"
REPOSITORY = "https://github.com/Naseer-010/Get-hired"
NPM_PLATFORM_PREFIX = f"@nonseer010/{NAME}-"
PYTHON_DIST = "get-hired-cli"
PYTHON_NAME = "get_hired_cli"
SUMMARY = "A terminal career agent for job discovery, ranking and review."
PROJECT_NOTICES = tuple(
    (name, (ROOT / name).read_bytes(), 0o644)
    for name in ("LICENSE", "NOTICE")
)
SIDECAR = Path("sidecar/playwright")


@dataclass(frozen=True)
class Platform:
    executable: str
    npm_os: str
    wheel_tag: str

    @property
    def npm_name(self):
        return f"{NPM_PLATFORM_PREFIX}{self.npm_os}-x64"


WINDOWS = Platform("get-hired.exe", "win32", "win_amd64")
PLATFORMS = {
    "x86_64-unknown-linux-gnu": Platform("get-hired", "linux", "linux_x86_64"),
    "x86_64-pc-windows-msvc": WINDOWS,
    "x86_64-pc-windows-gnu": WINDOWS,
}

NPM_ENTRY = """#!/usr/bin/env node
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const runnable = process.platform === 'win32' ? 'get-hired.exe' : 'get-hired';
let executable = path.join(__dirname, 'native', runnable);
if (!fs.existsSync(executable)) {
  const target = process.platform + '-' + process.arch;
  try {
    executable = require.resolve('@@NPM_PLATFORM_PREFIX@@' + target + '/native/' + runnable);
  } catch {
    console.error('Get Hired needs its native package for ' + target +
      '. Supported platforms are x64 Linux (glibc) and x64 Windows.');
    process.exit(1);
  }
}
const child = spawnSync(executable, process.argv.slice(2), { stdio: 'inherit' });
if (child.error) {
  console.error('Could not start Get Hired: ' + child.error.message);
  process.exit(1);
}
if (child.signal) {
  if (process.platform !== 'win32') process.kill(process.pid, child.signal);
  process.exit(130);
}
process.exit(child.status);
""".replace("@@NPM_PLATFORM_PREFIX@@", NPM_PLATFORM_PREFIX).encode()

PYTHON_ENTRY = b"""import os
from pathlib import Path
import subprocess
import sys


def main():
    executable = Path(__file__).resolve().parent / "native" / (
        "get-hired.exe" if os.name == "nt" else "get-hired"
    )
    command = [str(executable), *sys.argv[1:]]
    if os.name == "nt":
        try:
            return subprocess.call(command)
        except KeyboardInterrupt:
            return 130
    os.execv(command[0], command)
"""

PACKAGE_README = b"""# Get Hired

Run `get-hired` in a terminal to set up your model, profile, and delivery mode.
Use `/connect` to link Gmail or Telegram and `/remote` to choose when scheduled work runs.
From a native download, run the bundled `get-hired` or `get-hired.exe` from a terminal.

PDF resume import needs Poppler on PATH and DOCX import needs Python 3.

If you use browser-based application preparation, install Node.js 20+, then
run `npm ci` and `npx playwright install chromium` from the bundled
`sidecar/playwright` directory. Set `apply.sidecar_script` to the absolute path
of its `index.mjs` in your Get Hired config. For installations without browser
support, run `get-hired settings set apply.enabled false`.

See https://github.com/Naseer-010/Get-hired for setup and usage.
See LICENSE and NOTICE for licensing and attribution.
"""


def release_version():
    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'^\[workspace\.package\][ \t]*\nversion\s*=\s*"(\d+\.\d+\.\d+)"', cargo, re.M)
    if not match:
        raise ValueError("Set a release version (major.minor.patch) in [workspace.package].")
    return match[1]


def read_binary(path, platform):
    data = path.read_bytes()
    if platform.npm_os == "win32" and len(data) >= 64 and data.startswith(b"MZ"):
        offset, = struct.unpack_from("<I", data, 0x3C)
        if len(data) >= offset + 26 and data[offset:offset + 6] == b"PE\0\0\x64\x86":
            # AMD64 PE32+ executable, excluding DLLs.
            flags, magic = struct.unpack_from("<HH", data, offset + 22)
            if flags & 2 and not flags & 0x2000 and magic == 0x20B:
                return data
    if platform.npm_os == "linux" and len(data) >= 64 and data.startswith(b"\x7fELF\x02\x01"):
        kind, machine = struct.unpack_from("<HH", data, 16)
        if kind in (2, 3) and machine == 62:
            return data
    raise ValueError(f"{path} is not an x64 executable for {platform.npm_os}.")


def write_tar(path, entries):
    with path.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as out:
        with tarfile.open(fileobj=out, mode="w") as archive:
            for name, data, mode in entries:
                info = tarfile.TarInfo(name)
                info.size = len(data)
                info.mode = mode
                archive.addfile(info, io.BytesIO(data))


def write_zip(path, entries):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, data, mode in entries:
            entry = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            entry.create_system = 3
            entry.external_attr = (stat.S_IFREG | mode) << 16
            archive.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED)


def npm_readme():
    """Use the main user guide on npm, where repository-relative links would break."""
    text = (ROOT / "README.md").read_text(encoding="utf-8")
    return re.sub(
        r"\]\((?!https?://|#)([^)]+)\)",
        lambda match: f"]({REPOSITORY}/blob/master/{match[1]})",
        text,
    ).encode()


def npm_package(output, version, platform=None, payload=()):
    manifest = {
        "name": platform.npm_name if platform else NAME,
        "version": version,
        "description": SUMMARY,
        "repository": {"type": "git", "url": f"git+{REPOSITORY}.git"},
        "homepage": f"{REPOSITORY}#readme",
        "bugs": {"url": f"{REPOSITORY}/issues"},
        "license": "Apache-2.0",
        "engines": {"node": ">=20"},
        "bin": {"get-hired": "cli.cjs"},
    }
    if os.environ.get("GITHUB_SHA"):
        manifest["getHiredCommit"] = os.environ["GITHUB_SHA"]
    if platform:
        manifest.update(os=[platform.npm_os], cpu=["x64"])
        manifest["publishConfig"] = {"access": "public"}
        if platform.npm_os == "linux":
            manifest["libc"] = ["glibc"]
    else:
        manifest["optionalDependencies"] = {item.npm_name: version for item in PLATFORMS.values()}
    artifacts = [
        ("package/package.json", json.dumps(manifest, indent=2).encode() + b"\n", 0o644),
        ("package/cli.cjs", NPM_ENTRY, 0o755),
        ("package/README.md", PACKAGE_README if platform else npm_readme(), 0o644),
        *((f"package/{name}", data, mode) for name, data, mode in PROJECT_NOTICES),
        *((f"package/native/{name}", data, mode) for name, data, mode in payload),
    ]
    tarball_name = manifest["name"].removeprefix("@").replace("/", "-")
    path = output / f"{tarball_name}-{version}.tgz"
    write_tar(path, artifacts)
    return path


def python_wheel(output, version, platform, payload, notices=()):
    tag = f"py3-none-{platform.wheel_tag}"
    dist_info = f"{PYTHON_NAME}-{version}.dist-info"
    metadata = (
        f"Metadata-Version: 2.1\nName: {PYTHON_DIST}\nVersion: {version}\n"
        f"Summary: {SUMMARY}\nLicense: Apache License 2.0\nRequires-Python: >=3.10\n\n"
    )
    wheel = (
        f"Wheel-Version: 1.0\nGenerator: get-hired package_native.py\n"
        f"Root-Is-Purelib: false\nTag: {tag}\n"
    )
    artifacts = [
        (f"{PYTHON_NAME}/__init__.py", PYTHON_ENTRY, 0o644),
        (f"{PYTHON_NAME}/README.md", PACKAGE_README, 0o644),
        *((f"{PYTHON_NAME}/native/{name}", data, mode) for name, data, mode in payload),
        (f"{dist_info}/METADATA", metadata.encode(), 0o644),
        (f"{dist_info}/WHEEL", wheel.encode(), 0o644),
        (f"{dist_info}/entry_points.txt", b"[console_scripts]\nget-hired = get_hired_cli:main\n", 0o644),
        *((f"{dist_info}/{name}", data, mode) for name, data, mode in PROJECT_NOTICES),
        *((f"{dist_info}/licenses/{file.name}", file.read_bytes(), 0o644) for file in notices),
    ]
    record = f"{dist_info}/RECORD"
    stream = io.StringIO()
    writer = csv.writer(stream, lineterminator="\n")
    for name, data, _ in artifacts:
        digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).decode().rstrip("=")
        writer.writerow((name, f"sha256={digest}", len(data)))
    writer.writerow((record, "", ""))
    artifacts.append((record, stream.getvalue().encode(), 0o644))
    path = output / f"{PYTHON_NAME}-{version}-{tag}.whl"
    write_zip(path, artifacts)
    return path


def package(output, version, target, binary, notices=()):
    platform = PLATFORMS[target]
    executable = read_binary(binary, platform)
    standalone = output / platform.executable
    if standalone.resolve() != binary.resolve():
        standalone.write_bytes(executable)
        standalone.chmod(0o755)
    # The release also ships a bare executable, with notices beside it.
    for name, data, _ in PROJECT_NOTICES:
        (output / name).write_bytes(data)
    payload = [(platform.executable, executable, 0o755)]
    for name in ("index.mjs", "package.json", "package-lock.json"):
        source = SIDECAR / name
        payload.append((source.as_posix(), (ROOT / source).read_bytes(), 0o644))

    native = f"get-hired-{version}-{target}"
    extension = "zip" if platform.npm_os == "win32" else "tar.gz"
    path = output / f"{native}.{extension}"
    files = [
        *payload,
        *PROJECT_NOTICES,
        ("README.md", PACKAGE_README, 0o644),
    ]
    writer = write_zip if extension == "zip" else write_tar
    writer(path, [(f"{native}/{name}", data, mode) for name, data, mode in files])
    return [
        standalone,
        path,
        npm_package(output, version, platform, payload),
        python_wheel(output, version, platform, payload, notices),
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "dist")
    parser.add_argument("--target", choices=PLATFORMS)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--wheel-notice", type=Path, action="append", default=[])
    parser.add_argument("--npm-meta", action="store_true", help="Build the cross-platform npm entry package.")
    args = parser.parse_args()
    if args.npm_meta and (args.target or args.binary or args.wheel_notice):
        parser.error("--npm-meta cannot be combined with binary packaging options")
    if not args.npm_meta and not (args.target and args.binary):
        parser.error("pass --target and --binary, or --npm-meta")
    if len({file.name for file in args.wheel_notice}) != len(args.wheel_notice):
        parser.error("--wheel-notice filenames must be unique")
    args.out.mkdir(exist_ok=True, parents=True)
    try:
        version = release_version()
        paths = (
            [npm_package(args.out, version)]
            if args.npm_meta
            else package(args.out, version, args.target, args.binary, args.wheel_notice)
        )
    except (OSError, ValueError) as error:
        parser.exit(1, f"Packaging failed: {error}\n")
    for path in paths:
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        checksum = path.with_name(path.name + ".sha256")
        checksum.write_text(f"{digest}  {path.name}\n", encoding="utf-8")
        print(path)


if __name__ == "__main__":
    main()
