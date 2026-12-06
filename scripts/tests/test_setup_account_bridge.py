"""Offline tests for the installer's installation.json: no network, no git."""
import json
import pathlib
import types
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parents[1] / "setup-account-bridge.sh"


def load_installer():
    """Execute the embedded Python without running main()."""
    text = SCRIPT.read_text(encoding="utf-8")
    embedded = text.split("<<'PY'\n", 1)[1].rsplit("\nPY", 1)[0]
    module = types.ModuleType("setup_account_bridge")
    module.__file__ = str(SCRIPT)
    exec(compile(embedded, str(SCRIPT), "exec"), module.__dict__)
    return module


class InstallationRecordTests(unittest.TestCase):
    def test_version_is_asked_of_the_venv_interpreter(self):
        installer = load_installer()
        commands = []

        def run(command, **kwargs):
            commands.append((command, kwargs))
            return types.SimpleNamespace(stdout="3.12\n")

        record = installer.installation_record(
            pathlib.Path("/home/me/bridge"),
            pathlib.Path("/home/me/bridge/.venv/bin/python"), "container", run)

        self.assertEqual(record["python_version"], "3.12")
        self.assertEqual(record["python"], "/home/me/bridge/.venv/bin/python")
        command, kwargs = commands[0]
        # The venv's interpreter is asked, isolated, and its answer is read.
        self.assertEqual(command[0], "/home/me/bridge/.venv/bin/python")
        self.assertEqual(command[1:3], ["-I", "-c"])
        self.assertIn("sys.version_info", command[3])
        self.assertTrue(kwargs["capture_output"])
        self.assertTrue(kwargs["text"])

    def test_record_is_the_shape_installation_json_documents(self):
        installer = load_installer()

        def run(command, **kwargs):
            return types.SimpleNamespace(stdout="3.12\n")

        record = installer.installation_record(
            pathlib.Path("/home/me/bridge"),
            pathlib.Path("/home/me/bridge/.venv/bin/python"), "host", run)

        self.assertEqual(set(record),
                         {"source", "commit", "python", "python_version",
                          "environment", "source_dir", "authenticated"})
        self.assertEqual(record["commit"], installer.SOURCE_COMMIT)
        self.assertEqual(record["source_dir"], "/home/me/bridge/source")
        self.assertFalse(record["authenticated"])
        # test-account.sh reads these two lines back out of the file.
        saved = json.dumps(record, indent=2) + "\n"
        self.assertIn('"commit": "', saved)
        self.assertIn('"python": "/home/me/bridge/.venv/bin/python"', saved)


if __name__ == "__main__":
    unittest.main()
