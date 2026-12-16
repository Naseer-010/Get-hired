#!/usr/bin/env python3
"""Install the public npm entry point and exercise it through npm's global shim."""

import argparse
import base64
from contextlib import closing, contextmanager
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import subprocess
import tarfile
import tempfile
from threading import Thread
from urllib.parse import unquote

from package_native import NAME, PLATFORMS, release_version


@contextmanager
def local_registry(output, target, version):
    """Serve the generated npm tarballs with their actual manifest metadata."""
    platform = PLATFORMS[target]
    tarballs = (
        output / f"{NAME}-{version}.tgz",
        output / f"{platform.npm_name[1:].replace('/', '-')}-{version}.tgz",
    )
    packages = {}
    downloads = {}
    for tarball in tarballs:
        with tarfile.open(tarball) as archive:
            manifest = json.load(archive.extractfile("package/package.json"))
        data = tarball.read_bytes()
        packages[manifest["name"]] = (manifest, tarball.name)
        downloads[tarball.name] = data

    class Registry(BaseHTTPRequestHandler):
        def do_GET(self):
            endpoint = unquote(self.path.removeprefix("/"))
            if endpoint in packages:
                manifest, filename = packages[endpoint]
                integrity = base64.b64encode(hashlib.sha512(downloads[filename]).digest()).decode("ascii")
                entry = {
                    **manifest,
                    "dist": {"tarball": registry_url + filename, "integrity": f"sha512-{integrity}"},
                }
                data = json.dumps({
                    "name": manifest["name"],
                    "dist-tags": {"latest": version},
                    "versions": {version: entry},
                }).encode("utf-8")
                content_type = "application/json"
            elif endpoint in downloads:
                data = downloads[endpoint]
                content_type = "application/octet-stream"
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    with ThreadingHTTPServer(("127.0.0.1", 0), Registry) as server:
        registry_url = f"http://127.0.0.1:{server.server_port}/"
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield registry_url
        finally:
            server.shutdown()
            thread.join()


def smoke_install(registry, version, expected_platform=None):
    npm = shutil.which("npm.cmd" if os.name == "nt" else "npm")
    if not npm:
        raise SystemExit("Install Node.js and npm before running the npm smoke test.")

    with tempfile.TemporaryDirectory(prefix="get-hired-npm-") as directory:
        root = Path(directory)
        prefix = root / "prefix"
        workspace = root / "workspace"
        config = workspace / "config.toml"
        for folder in (prefix, workspace):
            folder.mkdir()

        env = {key: value for key, value in os.environ.items() if not
               key.upper().startswith(("GET_HIRED", "NPM_CONFIG_"))}
        env.update(
            GET_HIRED__SCORING_LLM__PROVIDER="faux",
            GET_HIRED__DRAFTING_LLM__PROVIDER="faux",
            GET_HIRED__APPLY__ENABLED="false",
            RUST_LOG="warn",
        )
        npm_config = [
            f"--userconfig={root / 'user.npmrc'}",
            f"--globalconfig={root / 'global.npmrc'}",
            "--no-update-notifier",
        ]
        npm_global = [npm, *npm_config, "--global", "--prefix", str(prefix)]

        def run(command, capture=False):
            result = subprocess.run(command, cwd=root, env=env, text=True,
                                    capture_output=capture, timeout=90)
            if result.returncode and capture:
                raise RuntimeError(f"{command[0]} failed: {(result.stderr or result.stdout).strip()}")
            result.check_returncode()
            return result.stdout.strip() if capture else None

        package = NAME if version == "latest" else f"{NAME}@{version}"
        run([npm, "--version"])
        run([*npm_global, "install", f"--registry={registry}", f"--cache={root / 'cache'}",
             "--ignore-scripts", "--no-audit", "--no-fund",
             "--fetch-retries=0", package])
        modules = Path(run([*npm_global, "root"], capture=True))
        manifest = json.loads((modules / NAME / "package.json").read_text(encoding="utf-8"))
        installed_version = manifest["version"]
        if version != "latest" and installed_version != version:
            raise RuntimeError(f"Requested {version}, but installed {installed_version}")
        if expected_platform:
            optional = manifest.get("optionalDependencies", {})
            if optional.get(expected_platform.npm_name) != installed_version:
                raise RuntimeError(f"The entry package must depend on {expected_platform.npm_name}@{installed_version}")

        shim_directory = prefix if os.name == "nt" else prefix / "bin"
        env["PATH"] = os.pathsep.join([str(shim_directory), env["PATH"]])
        shim = shim_directory / ("get-hired.cmd" if os.name == "nt" else NAME)

        def agent(*args, capture=False):
            return run([str(shim), *args], capture=capture)

        output = agent("--version", capture=True)
        if output != f"{NAME} {installed_version}":
            raise RuntimeError(f"npm installed {installed_version}, but the CLI reported {output!r}")
        agent("--config", str(config), "init", str(workspace), "--quiet")
        agent("--config", str(config), "profile", "ingest", str(workspace / "data/profile.json"),
              "--faux", "--no-embed")
        agent("--config", str(config), "--dry-run", "run", "--faux")
        with closing(sqlite3.connect(workspace / "data/get-hired.db")) as db:
            matches = db.execute("SELECT count(*) FROM opportunities").fetchone()[0]
            drafts = db.execute("SELECT count(*) FROM drafts WHERE status = 'pending_approval'").fetchone()[0]
            deliveries = db.execute("SELECT count(*) FROM sent_messages").fetchone()[0]
        if not matches or not drafts or deliveries:
            raise RuntimeError(f"Unexpected dry run results: {matches} roles, {drafts} drafts, {deliveries} sends")
        print(f"PASS {output} via npm shim, {matches} roles, {drafts} awaiting approval, {deliveries} sends")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--dist", type=Path, help="Serve built npm tarballs from this directory.")
    source.add_argument("--published", help="Test an exact version or latest from the public registry.")
    parser.add_argument("--target", choices=PLATFORMS, help="Native build target for --dist.")
    args = parser.parse_args()

    if args.dist:
        if not args.target:
            parser.error("--dist requires --target")
        version = release_version()
        with local_registry(args.dist, args.target, version) as registry:
            smoke_install(registry, version, PLATFORMS[args.target])
    else:
        if args.target or not re.fullmatch(r"latest|[0-9]+\.[0-9]+\.[0-9]+", args.published):
            parser.error("--published accepts an exact release version or latest")
        smoke_install("https://registry.npmjs.org/", args.published)


if __name__ == "__main__":
    main()
