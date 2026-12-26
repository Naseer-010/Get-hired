"""Plan, stamp and publish one tested npm release from master."""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tarfile
import time
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import urlopen

from package_native import NAME, PLATFORMS, ROOT, release_version

REGISTRY = "https://registry.npmjs.org"
VERIFY_TIMEOUT = 600  # Allow for asynchronous npm processing and cached metadata.
POLL_INTERVAL = 15
TARGETS = ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc")
PACKAGES = {PLATFORMS[target].npm_name: target for target in TARGETS}
PACKAGES[NAME] = TARGETS[0]  # Publish the wrapper last.
STABLE = re.compile(r"(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)")


def versions(name):
    # All three packages already exist. Fail closed on HTTP or registry errors.
    with urlopen(f"{REGISTRY}/{quote(name, safe='@')}", timeout=30) as response:
        return json.load(response)["versions"]


def number(version):
    if not STABLE.fullmatch(version):
        raise ValueError(f"Expected a stable release version, got {version}")
    return tuple(map(int, version.split(".")))


def plan(floor, commit, published):
    stable = [(number(v), record.get("getHiredCommit"))
              for package in published for v, record in package.items() if STABLE.fullmatch(v)]
    highest = max(v for v, _ in stable)
    if any(sha == commit for _, sha in stable):
        if (highest, commit) not in stable:
            raise ValueError("This commit has already been superseded")
        return ".".join(map(str, highest))
    major, minor, patch = highest
    return ".".join(map(str, max(number(floor), (major, minor, patch + 1))))


def stamp(version, root=ROOT):
    number(version)
    cargo, lock = root / "Cargo.toml", root / "Cargo.lock"
    manifest, count = re.subn(r'(\[workspace\.package\]\s+version\s*=\s*)"[^"]+"',
                              rf'\g<1>"{version}"', cargo.read_text(encoding="utf-8"))
    locked, packages = re.subn(r'(\[\[package\]\]\nname = "get-hired-[^"]+"\nversion = )"[^"]+"(?!\nsource = )',
                               rf'\g<1>"{version}"', lock.read_text(encoding="utf-8"))
    if count != 1 or not packages:
        raise ValueError("Workspace version or local lock entries missing")
    cargo.write_text(manifest, encoding="utf-8")
    lock.write_text(locked, encoding="utf-8")


def integrity(path):
    return "sha512-" + base64.b64encode(hashlib.sha512(path.read_bytes()).digest()).decode()


def wait_for_publication(name, version, digest):
    """Poll public metadata after npm accepts an upload. Never retry the upload."""
    deadline = time.monotonic() + VERIFY_TIMEOUT
    while True:
        try:
            record = versions(name).get(version)
        except HTTPError as error:
            if error.code not in (404, 408, 429, 500, 502, 503, 504):
                raise
            reason = f"HTTP {error.code}"
        except (URLError, TimeoutError, ConnectionError) as error:
            reason = str(error) or type(error).__name__
        else:
            if record is not None:
                if record["dist"]["integrity"] != digest:
                    raise ValueError(f"Integrity mismatch for {name}@{version} on npm")
                print(f"Verified {name}@{version} on npm", flush=True)
                return
            reason = "version not yet visible"

        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise RuntimeError(
                f"npm accepted {name}@{version} but verification timed out after "
                f"{VERIFY_TIMEOUT}s ({reason}). Check npm and re-run failed jobs "
                "with the original artifacts once the version is visible."
            )
        print(f"Waiting for {name}@{version} on npm ({reason}, {remaining:.0f}s left)", flush=True)
        time.sleep(min(POLL_INTERVAL, remaining))


def publish(directory, version, commit):
    number(version)
    pending = []
    for name, target in PACKAGES.items():
        filename = name.lstrip("@").replace("/", "-") + f"-{version}.tgz"
        path = directory / f"get-hired-{target}" / filename
        with tarfile.open(path) as archive:
            meta = json.load(archive.extractfile("package/package.json"))
        if (meta["name"], meta["version"], meta["getHiredCommit"]) != (name, version, commit):
            raise ValueError(f"Wrong release artifact: {path}")
        if name == NAME and meta["optionalDependencies"] != {k: version for k in PACKAGES if k != NAME}:
            raise ValueError("Wrapper must pin both platform packages")
        registry = versions(name)
        if any(number(v) > number(version) for v in registry if STABLE.fullmatch(v)):
            raise ValueError(f"Newer release exists for {name}")
        digest = integrity(path)
        if version in registry:
            if registry[version]["dist"]["integrity"] != digest:
                raise ValueError(f"Different contents already published for {name}@{version}")
            print(f"Already published {name}@{version}")
        else:
            pending.append((name, path, digest))

    for name, path, digest in pending:
        subprocess.run(["npm", "publish", str(path.resolve()), "--access", "public",
                        "--tag", "latest", "--ignore-scripts", "--registry", REGISTRY], check=True)
        wait_for_publication(name, version, digest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("plan").add_argument("commit")
    commands.add_parser("stamp").add_argument("version")
    upload = commands.add_parser("publish")
    upload.add_argument("directory", type=Path)
    upload.add_argument("version")
    upload.add_argument("commit")
    args = parser.parse_args()
    if args.command == "plan":
        published = [versions(name) for name in PACKAGES]
        for package in published:
            newest = max((v for v in package if STABLE.fullmatch(v)), key=number)
            previous = package[newest].get("getHiredCommit")
            if previous:
                if not re.fullmatch("[a-f0-9]{40}", previous):
                    raise ValueError("Invalid previous release commit")
                subprocess.run(["git", "merge-base", "--is-ancestor", previous, args.commit], check=True)
        print(plan(release_version(), args.commit, published))
    elif args.command == "stamp":
        stamp(args.version)
    else:
        publish(args.directory, args.version, args.commit)
