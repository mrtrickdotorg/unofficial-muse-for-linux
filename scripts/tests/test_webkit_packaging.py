"""Regression checks for WebKit's AppDir-only lookup."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

PATCHER = Path(__file__).resolve().parents[1] / "patch-webkit-path.py"
ENGINES = {
    "webkitgtk-6.0": "libwebkitgtk-6.0.so.4",
    "webkit2gtk-4.1": "libwebkit2gtk-4.1.so.0",
}


class WebKitPackagingTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.lib = Path(temporary.name)

    def library(self, engine, source):
        directory = f"/usr/lib/x86_64-linux-gnu/{engine}".encode()

        def path(suffix):
            if source == "legacy":
                old = f"/tmp/.{engine}-umfl".encode()
                return (old + suffix).ljust(len(directory + suffix), b"\0")
            return directory + suffix

        data = b"\0" + path(b"") + b"\0other\0" + path(b"/injected-bundle/") + b"\0"
        file = self.lib / ENGINES[engine]
        file.write_bytes(data)
        return file, data

    def patch(self):
        return subprocess.run([sys.executable, PATCHER, self.lib], capture_output=True, text=True)

    def assert_relative_lookup(self, source):
        inputs = {engine: self.library(engine, source) for engine in ENGINES}
        result = self.patch()
        self.assertEqual(result.returncode, 0, result.stderr)
        for engine, (file, original) in inputs.items():
            data = file.read_bytes()
            self.assertEqual(len(data), len(original))
            relative = f"./{engine}".encode()
            fields = data.split(b"\0")
            self.assertIn(relative, fields)
            self.assertIn(relative + b"/injected-bundle/", fields)
            self.assertNotIn(b"/tmp/", data)
        self.assertEqual(self.patch().returncode, 0, "repacking should be idempotent")

    def test_both_engines_use_relative_lookup(self):
        self.assert_relative_lookup("package")

    def test_repack_replaces_old_shared_paths(self):
        self.assert_relative_lookup("legacy")

    def test_unrecognized_second_engine_refuses_to_package(self):
        file, original = self.library("webkitgtk-6.0", "package")
        (self.lib / ENGINES["webkit2gtk-4.1"]).write_bytes(b"unknown")
        self.assertNotEqual(self.patch().returncode, 0)
        self.assertEqual(file.read_bytes(), original)

    def test_unexpected_path_suffix_refuses_to_package(self):
        file, original = self.library("webkitgtk-6.0", "package")
        file.write_bytes(original + b"/usr/lib/x86_64-linux-gnu/webkitgtk-6.0/unknown\0")
        self.library("webkit2gtk-4.1", "package")
        self.assertNotEqual(self.patch().returncode, 0)

    def test_soname_symlink_cannot_point_outside_bundle(self):
        file, original = self.library("webkitgtk-6.0", "package")
        self.library("webkit2gtk-4.1", "package")
        with tempfile.TemporaryDirectory() as outside:
            target = Path(outside) / file.name
            file.rename(target)
            file.symlink_to(target)
            self.assertNotEqual(self.patch().returncode, 0)
            self.assertEqual(target.read_bytes(), original)
