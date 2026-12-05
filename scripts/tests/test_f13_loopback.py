"""Exercise the F13 launcher's preflight without building or starting Loom or Otter."""
import importlib.util
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/test-f13-loopback.py"
SPEC = importlib.util.spec_from_file_location("f13_loopback", SCRIPT)
F13 = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(F13)


class FixturePreflightTests(unittest.TestCase):
    def setUp(self):
        parent = ROOT / ".tmp"
        self.assertEqual(parent.resolve(), parent)
        parent.mkdir(exist_ok=True)
        temp = tempfile.TemporaryDirectory(prefix="f13-preflight-", dir=parent)
        self.addCleanup(temp.cleanup)
        self.work = Path(temp.name)
        self.repo = self.work / "repo"
        self.repo.mkdir()

    def test_help_before_dependency_and_scratch_on_fresh_checkout(self):
        scripts = self.repo / "scripts"
        scripts.mkdir()
        launcher = shutil.copyfile(SCRIPT, scripts / SCRIPT.name)
        # Isolated Python without site-packages, regardless of the developer's environment.
        cmd = [sys.executable, "-I", "-S", "-B", str(launcher)]
        help_result = subprocess.run([*cmd, "--help"], cwd=self.repo, capture_output=True,
                                     text=True, timeout=10)
        self.assertEqual(help_result.returncode, 0, help_result.stderr)
        self.assertIn(F13.PIN, help_result.stdout)
        self.assertIn("cryptography", help_result.stdout)
        self.assertFalse((self.repo / ".tmp").exists())

        missing = subprocess.run([*cmd, "unused-loom"], cwd=self.repo, capture_output=True,
                                 text=True, timeout=10)
        self.assertEqual(missing.returncode, 2, missing.stderr)
        self.assertIn("requires Python cryptography", missing.stderr)
        self.assertNotIn("Traceback", missing.stderr)
        self.assertFalse((self.repo / ".tmp").exists())

    @unittest.skipUnless(ROOT.drive.upper() == "C:", "F13 requires a local C: checkout")
    def test_scratch_parent_creates_and_reuses_only_the_project_directory(self):
        parent = self.repo / ".tmp"
        self.assertFalse(parent.exists())
        self.assertEqual(F13.scratch_parent(self.repo), parent)
        marker = parent / "existing.txt"
        marker.write_text("unchanged", encoding="utf-8")
        self.assertEqual(F13.scratch_parent(self.repo), parent)
        self.assertEqual(marker.read_text(encoding="utf-8"), "unchanged")

    @unittest.skipUnless(ROOT.drive.upper() == "C:", "Windows directory junction required")
    def test_external_junction_is_refused_without_writing_its_target(self):
        outside = self.work / "outside"
        outside.mkdir()
        marker = outside / "keep.txt"
        marker.write_text("unchanged", encoding="utf-8")
        subprocess.run(["cmd.exe", "/d", "/c", "mklink", "/J", r"repo\.tmp", "outside"],
                       cwd=self.work, check=True, capture_output=True)
        link = self.repo / ".tmp"
        self.addCleanup(link.rmdir)  # Only the owned junction, not its target.
        self.assertEqual(link.resolve(strict=True), outside)
        with self.assertRaisesRegex(ValueError, "ordinary directory inside"):
            F13.scratch_parent(self.repo)
        self.assertEqual(list(outside.iterdir()), [marker])
        self.assertEqual(marker.read_text(encoding="utf-8"), "unchanged")

    @unittest.skipUnless(ROOT.drive.upper() == "C:", "F13 requires a local C: checkout")
    def test_pin_and_clean_tree_include_nonignored_untracked_files(self):
        subprocess.run(["git", "init", "-q"], cwd=self.repo, check=True)
        git = subprocess.check_output
        head = "0" * 40

        def fixture_head(command, **kwargs):
            if command[1:] == ["rev-parse", "--show-toplevel", "HEAD"]:
                return f"{self.repo.as_posix()}\n{head}\n"
            return git(command, **kwargs)  # Real status of the disposable repository.

        with patch.object(F13.subprocess, "check_output", side_effect=fixture_head):
            with self.assertRaisesRegex(ValueError, F13.PIN):
                F13.pinned_checkout(self.repo)
            head = F13.PIN
            self.assertEqual(F13.pinned_checkout(self.repo), self.repo)
            (self.repo / "unexpected.rs").write_text("fn fixture() {}\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "clean Loom checkout"):
                F13.pinned_checkout(self.repo)
            subprocess.run(["git", "add", "--", "unexpected.rs"], cwd=self.repo, check=True)
            with self.assertRaisesRegex(ValueError, "clean Loom checkout"):
                F13.pinned_checkout(self.repo)


if __name__ == "__main__":
    unittest.main()
