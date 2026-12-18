#!/usr/bin/env python3
"""Check binary validation and release archive contents without a target toolchain."""

import base64
import csv
import hashlib
import io
import json
from pathlib import Path
import struct
import tarfile
import tempfile
import unittest
import zipfile

from package_native import NAME, PLATFORMS, ROOT, npm_package, package


LINUX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-msvc"
VERSION = "1.2.3"
NOTICE_FILES = ("LICENSE", "NOTICE")


def linux_stub():
    header = bytearray(64)
    header[:6] = b"\x7fELF\x02\x01"
    struct.pack_into("<HH", header, 16, 3, 62)
    return header


def windows_stub():
    header = bytearray(96)
    header[:2] = b"MZ"
    struct.pack_into("<I", header, 0x3C, 64)
    header[64:68] = b"PE\0\0"
    struct.pack_into("<H", header, 68, 0x8664)
    struct.pack_into("<HH", header, 86, 2, 0x20B)
    return header


class PackageTests(unittest.TestCase):
    def test_archives_wheel_record_and_npm_metadata(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            notice = output / "Example-Notice"
            notice.write_text("license test", encoding="utf-8")
            binaries = {LINUX: linux_stub(), WINDOWS: windows_stub()}
            for target, contents in binaries.items():
                with self.subTest(target=target):
                    platform = PLATFORMS[target]
                    binary = output / platform.executable
                    binary.write_bytes(contents)
                    standalone, native, npm, wheel = package(output, VERSION, target, binary, [notice])
                    self.assertEqual(standalone.read_bytes(), contents)
                    self.assertEqual(npm.name, f"nonseer010-get-hired-{platform.npm_os}-x64-{VERSION}.tgz")
                    native_dir = f"get-hired-{VERSION}-{target}"
                    native_name = f"{native_dir}/{binary.name}"
                    for name in NOTICE_FILES:
                        self.assertEqual((output / name).read_bytes(), (ROOT / name).read_bytes())
                    if native.suffix == ".zip":
                        with zipfile.ZipFile(native) as archive:
                            self.assertEqual(archive.read(native_name), contents)
                            for name in NOTICE_FILES:
                                self.assertEqual(archive.read(f"{native_dir}/{name}"), (ROOT / name).read_bytes())
                    else:
                        with tarfile.open(native) as archive:
                            self.assertEqual(archive.extractfile(native_name).read(), contents)
                            self.assertEqual(archive.getmember(native_name).mode, 0o755)
                            for name in NOTICE_FILES:
                                self.assertEqual(
                                    archive.extractfile(f"{native_dir}/{name}").read(),
                                    (ROOT / name).read_bytes(),
                                )
                    with tarfile.open(npm) as archive:
                        manifest = json.load(archive.extractfile("package/package.json"))
                        self.assertEqual(manifest["name"], f"@nonseer010/get-hired-{platform.npm_os}-x64")
                        self.assertEqual(manifest["version"], VERSION)
                        self.assertEqual(manifest["publishConfig"], {"access": "public"})
                        self.assertEqual(manifest["os"], [platform.npm_os])
                        self.assertEqual(manifest["cpu"], ["x64"])
                        if platform.npm_os == "linux":
                            self.assertEqual(manifest["libc"], ["glibc"])
                        else:
                            self.assertNotIn("libc", manifest)
                        self.assertEqual(manifest["bin"]["get-hired"], "cli.cjs")
                        self.assert_npm_notices(archive, manifest)
                        self.assertTrue(archive.getmember(f"package/native/{binary.name}").mode & 0o100)
                    with zipfile.ZipFile(wheel) as archive:
                        self.assertIn("get_hired_cli/native/sidecar/playwright/index.mjs", archive.namelist())
                        dist_info = f"get_hired_cli-{VERSION}.dist-info"
                        self.assertIn(b"\nLicense: Apache License 2.0\n", archive.read(f"{dist_info}/METADATA"))
                        for name in NOTICE_FILES:
                            self.assertEqual(archive.read(f"{dist_info}/{name}"), (ROOT / name).read_bytes())
                        self.assertEqual(
                            archive.read(f"get_hired_cli-{VERSION}.dist-info/licenses/{notice.name}"),
                            b"license test",
                        )
                        record = f"{dist_info}/RECORD"
                        entries = list(csv.reader(io.StringIO(archive.read(record).decode())))
                        self.assertCountEqual([entry[0] for entry in entries], archive.namelist())
                        for name, digest, size in entries:
                            if name == record:
                                self.assertEqual((digest, size), ("", ""))
                                continue
                            data = archive.read(name)
                            expected = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).decode().rstrip("=")
                            self.assertEqual((digest, int(size)), (f"sha256={expected}", len(data)))

    def test_repacked_artifacts_are_deterministic_and_reject_wrong_platform(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            binary = output / "get-hired"
            binary.write_bytes(linux_stub())
            first = [path.read_bytes() for path in package(output, VERSION, LINUX, binary)]
            second = [path.read_bytes() for path in package(output, VERSION, LINUX, binary)]
            self.assertEqual(first, second)
            with self.assertRaisesRegex(ValueError, "not an x64 executable for win32"):
                package(output, VERSION, WINDOWS, binary)

    def test_npm_entry_pins_both_supported_platform_packages(self):
        with tempfile.TemporaryDirectory() as directory:
            path = npm_package(Path(directory), VERSION)
            self.assertEqual(path.name, f"get-hired-{VERSION}.tgz")
            with tarfile.open(path) as archive:
                manifest = json.load(archive.extractfile("package/package.json"))
                self.assertEqual(manifest["name"], NAME)
                readme = archive.extractfile("package/README.md").read().decode()
                self.assertIn("## Slash commands", readme)
                self.assertIn("## Connect a model", readme)
                self.assertIn("https://github.com/Naseer-010/Get-hired/blob/master/docs/windows.md", readme)
                self.assertNotIn("](docs/", readme)
                self.assertIn("](#install)", readme)
                self.assertEqual(manifest["bin"], {"get-hired": "cli.cjs"})
                self.assertFalse(any(name.startswith("package/native/") for name in archive.getnames()))
                self.assert_npm_notices(archive, manifest)
                self.assertEqual(manifest["optionalDependencies"], {
                    "@nonseer010/get-hired-linux-x64": VERSION,
                    "@nonseer010/get-hired-win32-x64": VERSION,
                })
                self.assertTrue(archive.getmember("package/cli.cjs").mode & 0o100)

    def assert_npm_notices(self, archive, manifest):
        self.assertEqual(manifest["license"], "Apache-2.0")
        for name in NOTICE_FILES:
            self.assertEqual(archive.extractfile(f"package/{name}").read(), (ROOT / name).read_bytes())


if __name__ == "__main__":
    unittest.main()
