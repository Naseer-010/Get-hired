# Native downloads and package builds

`Get-Hired-Linux.run` is an executable Bash installer with an embedded source archive. It's given a `.run` suffix so the download is easy to identify. Start it with `bash Get-Hired-Linux.run` or make it executable with `chmod +x`. The Windows `.cmd` bundle uses the corresponding Windows launcher. These launchers build and install the Rust executable and guide system dependency setup.

Prebuilt distributions launch directly. Linux uses an x64 ELF executable named `get-hired`. Windows uses an x64 console executable named `get-hired.exe`. The npm and pip packages install that same executable behind a `get-hired` command. End users installing a prebuilt package do not need Rust.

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

PDF imports use the system's Poppler tools and DOCX imports use Python 3. Browser-based application preparation also needs Node.js 20 or newer and Playwright Chromium. The prebuilt packages carry the sidecar's source and lockfile, so you can copy its `sidecar/playwright` directory to a user-controlled location, run `npm ci` and `npx playwright install chromium` there, and set `apply.sidecar_script` to the absolute path of `index.mjs`. Run `get-hired settings set apply.enabled false` if you plan to use the app without browser support. The source launchers still offer dependency setup and service management for their respective platforms.

## Publish when ready

The workflow builds downloadable artifacts. To release to npm, place both platform tarballs and one copy of the unscoped entry tarball in `dist/`. Publish `@nonseer010/get-hired-linux-x64` and `@nonseer010/get-hired-win32-x64` publicly before publishing `get-hired`. npm uses the entry package's optional dependencies to install the matching platform package.

```sh
npm publish ./dist/nonseer010-get-hired-linux-x64-0.1.2.tgz --access public
npm publish ./dist/nonseer010-get-hired-win32-x64-0.1.2.tgz --access public
npm publish ./dist/get-hired-0.1.2.tgz
```

For PyPI, use the Windows wheel and the workflow's repaired manylinux wheel. The raw `linux_x86_64` wheel is for direct local installation. If building for PyPI locally, create the manylinux wheel with the same command as CI:

```sh
python3 -m pip install auditwheel patchelf
auditwheel repair --plat manylinux_2_34_x86_64 --only-plat -w dist dist/*-linux_x86_64.whl
```

Check registry name availability and test the installation from a separate environment before publishing. Once published, `npm install -g get-hired` or `pip install get-hired-cli` installs the matching build.
