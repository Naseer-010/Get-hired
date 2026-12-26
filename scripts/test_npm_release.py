"""Offline release checks. Every registry access and publish command is simulated."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

import npm_release as release
from package_native import PLATFORMS, npm_package


class ReleaseTests(unittest.TestCase):
    def test_plan_uses_all_versions_and_the_workspace_floor(self):
        published = [{"0.1.1": {}, "0.1.2": {}, "0.2.0-beta.1": {}}, {"0.1.2": {}}]
        self.assertEqual(release.plan("0.1.3", "new", published), "0.1.3")
        published[1]["0.1.9"] = {"getHiredCommit": "old"}
        self.assertEqual(release.plan("0.1.3", "new", published), "0.1.10")
        self.assertEqual(release.plan("0.2.0", "new", published), "0.2.0")
        self.assertEqual(release.plan("0.1.3", "old", published), "0.1.9")
        published[1]["0.1.10"] = {}
        with self.assertRaises(ValueError):
            release.plan("0.1.3", "old", published)

    def test_version_stamp_leaves_external_dependencies_alone(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("Cargo.toml", "Cargo.lock"):
                (root / name).write_bytes((release.ROOT / name).read_bytes())
            release.stamp("1.2.3", root)
            self.assertIn('version = "1.2.3"', (root / "Cargo.toml").read_text())
            lock = (root / "Cargo.lock").read_text()
            self.assertIn('name = "get-hired-cli"\nversion = "1.2.3"', lock)
            release.stamp(release.release_version(), root)
            self.assertEqual((root / "Cargo.lock").read_text(), (release.ROOT / "Cargo.lock").read_text())

    @patch.object(release, "time")
    @patch.object(release, "versions")
    def test_waits_for_delayed_registry_and_retries_transient_reads(self, versions, clock):
        clock.monotonic.side_effect = [0, 0, 15, 30, 45, 60, 75, 90]
        versions.side_effect = [
            {}, {}, {}, {}, {}, TimeoutError(), HTTPError("npm", 503, "busy", {}, None),
            {"0.1.3": {"dist": {"integrity": "expected"}}},
        ]
        release.wait_for_publication("get-hired", "0.1.3", "expected")
        self.assertGreater(sum(call.args[0] for call in clock.sleep.call_args_list), 60)

    @patch.object(release.time, "sleep")
    @patch.object(release, "versions")
    def test_verification_stops_on_mismatch_or_denied_access(self, versions, sleep):
        versions.return_value = {"0.1.3": {"dist": {"integrity": "different"}}}
        with self.assertRaisesRegex(ValueError, "Integrity mismatch"):
            release.wait_for_publication("get-hired", "0.1.3", "expected")
        versions.side_effect = HTTPError("npm", 403, "denied", {}, None)
        with self.assertRaises(HTTPError):
            release.wait_for_publication("get-hired", "0.1.3", "expected")
        sleep.assert_not_called()

    @patch.object(release, "time")
    @patch.object(release, "versions", return_value={})
    def test_verification_timeout_with_final_check(self, versions, clock):
        clock.monotonic.side_effect = [0, release.VERIFY_TIMEOUT - 2, release.VERIFY_TIMEOUT]
        with self.assertRaisesRegex(RuntimeError, "get-hired@0.1.3.*timed out"):
            release.wait_for_publication("get-hired", "0.1.3", "expected")
        clock.sleep.assert_called_once_with(2)
        self.assertEqual(versions.call_count, 2)

    @patch.dict(os.environ, GITHUB_SHA="abc")
    def test_publish_order_retry_and_conflicts(self):
        registry = {name: {} for name in release.PACKAGES}
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = {}
            for name, target in release.PACKAGES.items():
                output = root / f"get-hired-{target}"
                output.mkdir(exist_ok=True)
                platform = None if name == release.NAME else PLATFORMS[target]
                paths[npm_package(output, "0.1.3", platform)] = name
            calls = []

            def publish(command, check):
                self.assertTrue(check)
                self.assertEqual(command[:2], ["npm", "publish"])
                path = Path(command[2])
                name = paths[path]
                calls.append(name)
                registry[name]["0.1.3"] = {"dist": {"integrity": release.integrity(path)}}

            with patch.object(release, "versions", side_effect=registry.get), \
                    patch.object(release.subprocess, "run", side_effect=publish):
                release.publish(root, "0.1.3", "abc")
                self.assertEqual(calls, ["@nonseer010/get-hired-linux-x64",
                                         "@nonseer010/get-hired-win32-x64", "get-hired"])
                calls.clear()
                registry["get-hired"].clear()
                release.publish(root, "0.1.3", "abc")
                self.assertEqual(calls, ["get-hired"])
                registry["get-hired"]["0.1.3"]["dist"]["integrity"] = "conflict"
                with self.assertRaises(ValueError):
                    release.publish(root, "0.1.3", "abc")
                self.assertEqual(calls, ["get-hired"])


if __name__ == "__main__":
    unittest.main()
