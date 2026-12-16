#!/usr/bin/env python3
import base64
import hashlib
import io
from pathlib import Path
import re
import unittest
import zipfile
from package_windows_launcher import ROOT, build


class BundleTests(unittest.TestCase):
    def test_bundle_is_current_and_deterministic(self):
        self.assertEqual(build(), build())
        self.assertEqual((ROOT / 'Get-Hired-Windows.cmd').read_bytes(), build())

    def test_only_application_source_is_embedded_and_matches_checkout(self):
        text = build().decode('ascii')
        digest = re.search(r"\$script:BundleHash = '([a-f0-9]{64})'", text).group(1)
        body = re.split(r'(?m)^#==GET_HIRED_SOURCE_ZIP==\r?$', text)[1]
        payload = base64.b64decode(body)
        self.assertEqual(hashlib.sha256(payload).hexdigest(), digest)
        with zipfile.ZipFile(io.BytesIO(payload)) as archive:
            names = archive.namelist()
            self.assertIn('crates/cli/src/main.rs', names)
            self.assertIn('sidecar/playwright/package-lock.json', names)
            for name in ('LICENSE', 'NOTICE', 'LICENSE-MIT'):
                self.assertIn(name, names)
            for name in names:
                self.assertFalse(name.startswith('/') or '..' in Path(name).parts)
                self.assertNotIn('node_modules', name)
                self.assertNotIn('target/', name)
                self.assertNotIn('.env', name)
                self.assertEqual(archive.read(name), (ROOT / name).read_bytes())

    def test_cmd_wrapper_uses_current_file_without_user_argument_execution(self):
        wrapper = (ROOT / 'deploy/windows/bootstrap.cmd').read_text()
        self.assertIn('GET_HIRED_LAUNCHER=%~f0', wrapper)
        self.assertNotIn('%*', wrapper)
        self.assertIn('powershell.exe -NoLogo -NoProfile', wrapper)
        self.assertIn('exit /b %ERRORLEVEL%', wrapper)


if __name__ == '__main__':
    unittest.main()
