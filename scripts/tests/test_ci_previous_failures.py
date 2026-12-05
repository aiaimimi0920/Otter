"""A failure hint is exact, bounded, and never authorizes a package."""
import importlib.util
import json
from pathlib import Path
import sys
import unittest


ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
SPEC = importlib.util.spec_from_file_location("previous", ROOT / "scripts/ci_previous_failures.py")
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
SHA = "a" * 40
LINE = "2026-11-28T17:39:23.402Z         FAIL [   0.051s] (1727/2141) otter-native suite::case"


class PreviousTests(unittest.TestCase):
    def test_exact_deduplicated_filters_reject_expression_or_shell_text(self):
        log = "\n".join([LINE, LINE, LINE.replace("FAIL", "PASS"), LINE + ") | all()",
                         LINE.replace("otter-native suite::case", "otter-native::integration cli::case")])
        self.assertEqual(MODULE.filter_for(log), "(binary_id(=otter-native) & test(=suite::case)) | "
                         "(binary_id(=otter-native::integration) & test(=cli::case))")
        self.assertEqual(MODULE.filter_for("\n".join(LINE + str(i) for i in range(500))), "")
        self.assertEqual(MODULE.filter_for(LINE.replace("FAIL", "\x1b[31;1mFAIL\x1b[0m")),
                         MODULE.filter_for(LINE))

    def test_only_failed_exact_parent_push_and_candidate_are_consulted(self):
        run = dict(id=1, conclusion="failure", event="push", head_branch="main", head_sha=SHA)
        job = dict(id=2, name="build-windows-candidate", conclusion="failure")
        def read(path):
            if path.startswith("workflows/"):
                self.assertIn("head_sha=" + SHA, path)
                return json.dumps({"workflow_runs": [run]})
            if path == "runs/1/jobs?filter=latest":
                return json.dumps({"jobs": [job]})
            self.assertEqual(path, "jobs/2/logs")
            return LINE.encode()
        self.assertIn("suite::case", MODULE.previous(SHA, read))
        for key, value in (("head_sha", "b" * 40), ("head_branch", "dev"), ("conclusion", "success"),
                           ("event", "pull_request"), ("id", "1")):
            original = run[key]
            run[key] = value
            self.assertEqual(MODULE.previous(SHA, read), "")
            run[key] = original
        job["name"] = "compile-windows"
        self.assertEqual(MODULE.previous(SHA, read), "")
        self.assertEqual(MODULE.previous("0" * 40, lambda _: self.fail("no API expected")), "")

    def test_distributed_failed_lanes_are_deduplicated_and_release_is_ignored(self):
        run = dict(id=19, conclusion="failure", event="push", head_branch="main", head_sha=SHA)
        jobs = [dict(id=20 + index, name=name, conclusion=conclusion) for index, (name, conclusion)
                in enumerate((("standard-1", "success"), ("standard-2", "failure"),
                              ("standard-3", "failure"), ("interactive", "failure"),
                              ("windows-release", "failure")))]
        logs = {"jobs/21/logs": LINE, "jobs/22/logs": LINE,
                "jobs/23/logs": LINE.replace("suite::case", "desktop::case")}

        def read(path):
            if path.startswith("workflows/"):
                return json.dumps({"workflow_runs": [run]})
            if path == "runs/19/jobs?filter=latest":
                return json.dumps({"jobs": jobs})
            return logs[path].encode()

        self.assertEqual(MODULE.previous(SHA, read),
                         "(binary_id(=otter-native) & test(=desktop::case)) | "
                         "(binary_id(=otter-native) & test(=suite::case))")
