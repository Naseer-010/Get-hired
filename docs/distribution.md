# Distribution and package builds

## Install the published npm build

Use the same version on Windows and Linux x64.

```sh
npm install -g get-hired@latest
get-hired --version
get-hired
```

The entry package pins matching Windows and Linux binaries. If npm omits optional dependencies, install again with `npm install -g --include=optional get-hired@latest`.

If Windows cannot find the command, use `npm prefix -g` to find the directory containing the npm shim and add that directory to your user PATH. If PowerShell blocks `get-hired.ps1` under your execution policy, run `get-hired.cmd`.

The npm entry package installs the matching prebuilt executable. Release builds also produce native archives and Python wheels.

## Build the distributions

Use the [Build release packages workflow](../.github/workflows/native-packages.yml) to build both operating systems on native runners. Download the output artifacts from the completed run. To build locally, run the commands on the relevant target system.

The release workflow tests npm installs with the latest Node.js 26 and npm 12 releases.

On x64 Linux with glibc:

```sh
cargo build --locked --release --bin get-hired
python3 scripts/package_native.py --target x86_64-unknown-linux-gnu --binary target/release/get-hired \
  --wheel-notice /usr/share/doc/libssl3/copyright \
  --wheel-notice /usr/share/common-licenses/Apache-2.0
```

On x64 Windows with the Rust MSVC toolchain:

```powershell
cargo build --locked --release --bin get-hired
python scripts/package_native.py --target x86_64-pc-windows-msvc --binary target/release/get-hired.exe
```

The Linux notice paths above are for Ubuntu/Debian. Use the corresponding OpenSSL license files on another distribution if you will bundle its libraries in a manylinux wheel.

Build the cross-platform npm entry package once per version:

```sh
python3 scripts/package_native.py --npm-meta
```

The build writes the standalone executable, a native archive, npm tarball, pip wheel, and SHA-256 checksums into `dist/`. The workflow builds on Ubuntu 22.04 and also prepares a `manylinux_2_34_x86_64` wheel with its OpenSSL libraries bundled. The standalone Linux executable, npm package, and locally generated `linux_x86_64` wheel use the system's OpenSSL 3 (the `libssl3` package on Ubuntu 22.04). After downloading a standalone Linux file, run `chmod +x get-hired` before launching it.

## Install a local build

Native Linux archive:

```sh
tar xf dist/get-hired-0.1.3-x86_64-unknown-linux-gnu.tar.gz
./get-hired-0.1.3-x86_64-unknown-linux-gnu/get-hired
```

Native Windows archive:

```powershell
Expand-Archive .\dist\get-hired-0.1.3-x86_64-pc-windows-msvc.zip -DestinationPath .
.\get-hired-0.1.3-x86_64-pc-windows-msvc\get-hired.exe
```

Use the platform-specific npm tarball for local installs before registry publication:

```sh
npm install -g ./dist/nonseer010-get-hired-linux-x64-0.1.3.tgz
get-hired --version
```

Use `nonseer010-get-hired-win32-x64-0.1.3.tgz` on Windows.

For Python, install the wheel that matches your platform, preferably in a virtual environment or through `pipx`:

```sh
python3 -m pip install ./dist/get_hired_cli-0.1.3-py3-none-linux_x86_64.whl
get-hired --version
```

Windows uses `get_hired_cli-0.1.3-py3-none-win_amd64.whl`. Run `get-hired` in a terminal to open first-run setup.

## Optional dependencies

PDF imports use the system's Poppler tools and DOCX imports use Python 3. Browser-based application preparation also needs Node.js 20 or newer and Playwright Chromium. The prebuilt packages carry the sidecar's source and lockfile, so you can copy its `sidecar/playwright` directory to a user-controlled location, run `npm ci` and `npx playwright install chromium` there, and set `apply.sidecar_script` to the absolute path of `index.mjs`. Run `get-hired settings set apply.enabled false` if you plan to use the app without browser support.

## Verify an npm install

The `rust` and `windows` CI jobs test the packages built from the checkout. The smoke test serves them on a loopback registry, installs the unscoped entry package into a fresh global prefix, and checks that npm selected the scoped binary. It runs the generated command and verifies a sample search leaves a draft awaiting approval with zero sends.

To repeat the package check after building both tarballs for your platform:

```sh
npm exec --yes --package=npm@12 -- python3 scripts/smoke_npm.py --dist dist --target x86_64-unknown-linux-gnu
```

On Windows, use `python` and the `x86_64-pc-windows-msvc` target. Run **Verify published npm package** separately to exercise the public registry and its dist-tags.

## Automatic releases

Every push to `master` starts [Build release packages](../.github/workflows/native-packages.yml). A merge counts as one push even if the branch contains several commits. Documentation-only pushes count too. Pull requests and merge queues run [Verify](../.github/workflows/ci.yml) without publishing. Manual package builds can create a draft GitHub release on a matching tag and cannot publish to npm.

### One-time setup before merging

1. In GitHub, open **Settings → Environments** and create `npm`. Restrict deployments to the **master branch** using selected branches and tags. Leave required reviewers off for unattended releases. Restrict who can merge workflow changes through a branch ruleset.
2. In npm, open **Settings → Trusted Publisher → GitHub Actions** for each of [get-hired](https://www.npmjs.com/package/get-hired), [@nonseer010/get-hired-linux-x64](https://www.npmjs.com/package/@nonseer010/get-hired-linux-x64) and [@nonseer010/get-hired-win32-x64](https://www.npmjs.com/package/@nonseer010/get-hired-win32-x64).
3. Use owner `Naseer-010`, repository `Get-hired`, workflow filename `native-packages.yml` and environment `npm`. Allow direct `npm publish` on each. The job exchanges its GitHub identity for short-lived access. No npm token secret is required. See [npm trusted publishing](https://docs.npmjs.com/trusted-publishers/).

### What runs

1. GitHub queues pushes and runs all four verification jobs for the pushed commit. These cover Rust, the browser sidecar, the container and Windows. A failed job blocks release.
2. The planner reads the versions of all three packages, including stable version numbers published under a beta tag. It adds one patch to the highest number and uses the workspace version as a minimum. For example, `0.1.2` becomes `0.1.3`, then `0.1.4`. To start a new minor or major line, raise `[workspace.package].version` in `Cargo.toml` to a higher target such as `0.2.0` or `1.0.0`, run `cargo check --workspace` and commit both Cargo files.
3. Both runners stamp the same number into their temporary Cargo files, build release binaries and test local npm and Python installs. Only the temporary checkouts change. After future patch releases the source version can lag behind npm. The job summary records the version and commit. The workflow leaves the source tree unchanged.
4. The publish job checks all three tarballs, publishes Linux and Windows first, verifies their registry integrity, then publishes the wrapper with exact dependencies. Each uses `latest`. Two jobs install the exact public release on Linux and Windows. These post-publication tests cannot undo a release.

5. Once both public installs pass, the workflow verifies the SHA-256 checksums and tags the exact source commit. The [GitHub Release](https://github.com/Naseer-010/Get-hired/releases/latest) includes generated notes, Linux and Windows archives and their checksums. A retry compares the original files and refuses to move tags or overwrite downloads.
6. [Publish container](../.github/workflows/publish-container.yml) builds the same version from the tagged commit, checks the CLI version and runs the container smoke test. It publishes `ghcr.io/naseer-010/get-hired:vX.Y.Z` and updates `latest` only for the current GitHub release.

### Testing before a push

From the repository root on Linux, use the checkout binary to avoid running a globally installed copy.

```sh
cargo build --locked --bin get-hired
./target/debug/get-hired --version
python3 scripts/smoke.py
python3 scripts/test_native_packages.py
python3 scripts/test_npm_release.py
bash scripts/test_github_release.sh
python3 scripts/npm_release.py plan "$(git rev-parse HEAD)"
```

The last command reads public npm metadata and checks ancestry against local Git history. Use a full clone. For an isolated npm install, build the tarballs into a temporary directory and serve them through the test's loopback registry.

```sh
out=$(mktemp -d)
strip -o "$out/get-hired" target/debug/get-hired
python3 scripts/package_native.py --out "$out" --target x86_64-unknown-linux-gnu --binary "$out/get-hired"
python3 scripts/package_native.py --out "$out" --npm-meta
python3 scripts/smoke_npm.py --dist "$out" --target x86_64-unknown-linux-gnu
```

### Recovery

An npm upload can return HTTP 202 while the registry is still processing the package. The release job checks public metadata every 15 seconds for up to 10 minutes per package. It moves on only when the SHA-512 integrity matches the tested tarball. If verification times out, check `npm view <package>@<version> dist.integrity` and wait for the version to appear before retrying the failed jobs. A checksum mismatch requires investigation.

For `ENEEDAUTH`, look for `npm verbose oidc` in the publish step. If GitHub issued an identity but npm rejected the exchange, check the trusted publisher on the package named in the failed request. Each package needs its own configuration. From a signed-in maintainer account, run `npm trust list <package>` or open the package settings and compare the case-sensitive values with the setup above. Check that direct publishing is enabled on all three before retrying.

Use **Actions → Build release packages → Re-run failed jobs** to retry with the original tested artifacts. Publication across three packages is sequential. A retry skips identical published tarballs and stops on conflicting bytes or a newer release. If a later push has already shipped, fix forward on `master`. A partial release can consume a patch number. Never reuse an npm version for different contents. For a failed public install check, inspect `npm view get-hired dist-tags` and run **Verify published npm package** with the exact version or `latest`.

### GitHub release recovery

If a GitHub release or image job failed, retry failed jobs on the original run. To restore a missing release for an existing tag while artifacts are available, dispatch **Build release packages** with the successful master push run ID in `restore_run`. The workflow checks the source commit against the tag and uses the original archives. Select `draft_release` to keep a new release in draft. A manual build on a version tag can also prepare a draft without a prior run ID. Manual builds never publish to npm.

To rebuild a container, dispatch **Publish container** for its release tag. Only the latest GitHub release can update the floating image tag. See [container setup](operations.md#containers) for persistent configuration and data.

## Other distributions

For PyPI, use the Windows wheel and the workflow's repaired manylinux wheel. The raw `linux_x86_64` wheel is for direct local installation. If building for PyPI locally, create the manylinux wheel with the same command as CI:

```sh
python3 -m pip install auditwheel patchelf
auditwheel repair --plat manylinux_2_34_x86_64 --only-plat -w dist dist/*-linux_x86_64.whl
```

Once the wheels are published, `pip install get-hired-cli` installs the matching build.
