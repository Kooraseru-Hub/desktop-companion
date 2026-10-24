"""Verify dependency-based packaging without installing or starting VS Code."""

from pathlib import Path
import importlib.util
import json
import tempfile
import unittest
import zipfile

spec = importlib.util.spec_from_file_location("bridge_install", Path(__file__).with_name("install.py"))
installer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(installer)


class PackagingTests(unittest.TestCase):
    def test_renamed_entry_and_added_dependencies(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "nested").mkdir()
            (root / "renamed.cjs").write_text('require("./nested/added.cjs");')
            (root / "nested/added.cjs").write_text('require("../data.json");')
            (root / "data.json").write_text("{}")
            (root / "unrelated.cjs").write_text('throw Error("not a dependency");')
            (root / "package.json").write_text(json.dumps({
                "name": "renamed", "version": "0.0.1", "publisher": "example",
                "displayName": "Example", "description": "Example", "main": "renamed.cjs",
                "engines": {"vscode": "^1.93.0"},
            }))
            output = installer.package(root, root / "output.vsix")
            with zipfile.ZipFile(output) as archive:
                self.assertIn("extension/nested/added.cjs", archive.namelist())
                self.assertIn("extension/data.json", archive.namelist())
                self.assertNotIn("extension/unrelated.cjs", archive.namelist())

    def test_missing_dependency_fails(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "entry.cjs").write_text('require("./missing.cjs");')
            with self.assertRaisesRegex(ValueError, "Missing"):
                installer.module_files(root, "entry.cjs")

    def test_dependency_cannot_escape_owner(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "child").mkdir()
            (root / "outside.cjs").write_text("module.exports = {};")
            (root / "child/entry.cjs").write_text('require("../outside.cjs");')
            with self.assertRaisesRegex(ValueError, "escapes"):
                installer.module_files(root / "child", "entry.cjs")


if __name__ == "__main__":
    unittest.main()
