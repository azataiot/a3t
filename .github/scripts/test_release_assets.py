import importlib.util
import subprocess
import unittest
from pathlib import Path
from unittest import mock

spec = importlib.util.spec_from_file_location(
    "release_assets", Path(__file__).with_name("release-assets.py"))
release_assets = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_assets)


def result(code, stdout="", stderr=""):
    return subprocess.CompletedProcess(["gh"], code, stdout, stderr)


class LatestTag(unittest.TestCase):
    def test_no_release_yet(self):
        with mock.patch.object(release_assets.subprocess, "run",
                               return_value=result(1, stderr="gh: Not Found (HTTP 404)")):
            self.assertIsNone(release_assets.latest_tag())

    def test_older_release_exists(self):
        with mock.patch.object(release_assets.subprocess, "run",
                               return_value=result(0, stdout="v0.5.0\n")):
            self.assertEqual(release_assets.latest_tag(), "v0.5.0")

    def test_other_error_stops(self):
        with mock.patch.object(release_assets.subprocess, "run",
                               return_value=result(1, stderr="gh: Bad credentials (HTTP 401)")):
            with self.assertRaises(subprocess.CalledProcessError):
                release_assets.latest_tag()


class MakeLatest(unittest.TestCase):
    def test_first_release_is_latest(self):
        self.assertTrue(release_assets.make_latest("v0.6.0", None))

    def test_newer_release_is_latest(self):
        self.assertTrue(release_assets.make_latest("v0.6.0", "v0.5.0"))

    def test_older_release_is_not_latest(self):
        self.assertFalse(release_assets.make_latest("v0.5.1", "v0.6.0"))


if __name__ == "__main__":
    unittest.main()
