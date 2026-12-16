# Distribution and package builds

## Install the published npm build

Use the same version on Windows and Linux x64.

```sh
npm install -g get-hired@0.1.2
get-hired --version
get-hired
```

The `latest` tag currently resolves to 0.1.1. That wrapper expects the unpublished `get-hired-win32-x64` binary, so npm can finish the installation while the command fails to start on Windows. Version 0.1.2 selects the published scoped binaries. If the new command still fails and npm was configured to omit optional dependencies, install again with `npm install -g --include=optional get-hired@0.1.2`.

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
tar xf dist/get-hired-0.1.2-x86_64-unknown-linux-gnu.tar.gz
./get-hired-0.1.2-x86_64-unknown-linux-gnu/get-hired
```

Native Windows archive:

```powershell
Expand-Archive .\dist\get-hired-0.1.2-x86_64-pc-windows-msvc.zip -DestinationPath .
.\get-hired-0.1.2-x86_64-pc-windows-msvc\get-hired.exe
```

Use the platform-specific npm tarball for local installs before registry publication:

```sh
npm install -g ./dist/nonseer010-get-hired-linux-x64-0.1.2.tgz
get-hired --version
```

Use `nonseer010-get-hired-win32-x64-0.1.2.tgz` on Windows.

For Python, install the wheel that matches your platform, preferably in a virtual environment or through `pipx`:

```sh
python3 -m pip install ./dist/get_hired_cli-0.1.2-py3-none-linux_x86_64.whl
get-hired --version
```

Windows uses `get_hired_cli-0.1.2-py3-none-win_amd64.whl`. Run `get-hired` in a terminal to open first-run setup.

## Optional dependencies

PDF imports use the system's Poppler tools and DOCX imports use Python 3. Browser-based application preparation also needs Node.js 20 or newer and Playwright Chromium. The prebuilt packages carry the sidecar's source and lockfile, so you can copy its `sidecar/playwright` directory to a user-controlled location, run `npm ci` and `npx playwright install chromium` there, and set `apply.sidecar_script` to the absolute path of `index.mjs`. Run `get-hired settings set apply.enabled false` if you plan to use the app without browser support.

## Verify an npm install

The `rust` and `windows` CI jobs test the packages built from the checkout. The smoke test serves them on a loopback registry, installs the unscoped entry package into a fresh global prefix, and checks that npm selected the scoped binary. It runs the generated command and verifies a sample search leaves a draft awaiting approval with zero sends.

To repeat the package check after building both tarballs for your platform:

```sh
npm exec --yes --package=npm@12 -- python3 scripts/smoke_npm.py --dist dist --target x86_64-unknown-linux-gnu
```

On Windows, use `python` and the `x86_64-pc-windows-msvc` target. Run **Verify published npm package** separately to exercise the public registry and its dist-tags.

## Publish when ready

The workflow builds downloadable artifacts. Start with a new unpublished workspace version for changed artifacts. Collect both platform tarballs and one copy of the unscoped entry tarball for that same version in `dist/`. npm uses the entry package's optional dependencies to install the matching platform package.

```sh
# Use the unpublished version used to build these artifacts.
release=0.1.3
npm publish "./dist/nonseer010-get-hired-linux-x64-${release}.tgz" --access public --tag beta
npm publish "./dist/nonseer010-get-hired-win32-x64-${release}.tgz" --access public --tag beta
npm publish "./dist/get-hired-${release}.tgz" --tag beta
```

Run [Verify published npm package](../.github/workflows/npm-registry-smoke.yml) with the exact candidate version. It checks the public global install on Windows and Linux, launches the generated shim, reports the CLI version and runs a dry-run pipeline with sample data. For the already published 0.1.2 candidate, start at this verification step.

After both jobs pass, a maintainer can promote the verified entry package with `npm dist-tag add "get-hired@${release}" latest`. The entry package pins each binary by version, so the platform tags do not determine which binary it installs. Rerun the workflow with `latest` to check the default install and update the install instructions to `npm install -g get-hired`.

For PyPI, use the Windows wheel and the workflow's repaired manylinux wheel. The raw `linux_x86_64` wheel is for direct local installation. If building for PyPI locally, create the manylinux wheel with the same command as CI:

```sh
python3 -m pip install auditwheel patchelf
auditwheel repair --plat manylinux_2_34_x86_64 --only-plat -w dist dist/*-linux_x86_64.whl
```

Once the wheels are published, `pip install get-hired-cli` installs the matching build.


## GitHub release checklist

1. Bump the workspace to a new unpublished version, commit it and push the matching
   `vX.Y.Z` tag. The workflows compare that tag with the workspace version.
2. Configure the trusted publisher for `get-hired`,
   `@nonseer010/get-hired-linux-x64` and `@nonseer010/get-hired-win32-x64`.
   Set owner **Naseer-010**, repository **Get-hired** and workflow filename
   **native-packages.yml** in each package’s settings.
3. Dispatch **Build release packages** on the tag. Enable **draft_release**
   for GitHub release assets and **publish_npm** for the npm beta. Both steps
   wait for the Linux and Windows artifact builds and smoke tests. Use the
   resulting draft to review notes and assets before publishing it. If an npm
   publish fails partway, inspect which versions reached the registry before
   retrying and publish only the missing tested packages.
4. Run **Verify published npm package** with the exact version. Promote the
   wrapper only after both jobs pass and verify `latest` again.
5. To publish a container, dispatch **Publish container** on the same tag.
   The workflow tests the image before pushing the version tag and `latest`
   to `ghcr.io/naseer-010/get-hired`. After the first push, review the
   package’s visibility and make it public for anonymous pulls.

[GitHub Container registry guide](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry) · [npm trusted publishing guide](https://docs.npmjs.com/trusted-publishers/)
