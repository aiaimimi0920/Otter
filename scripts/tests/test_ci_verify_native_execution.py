"""The Windows coverage gate rejects dropped, swapped and duplicated tests."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ci_verify_native_execution as gate


class CoverageTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.plan = self.root / "plan"
        self.plan.mkdir()
        for name, cases in (
            ("selected", "abcd"), ("standard", "abc"), ("interactive", "d"),
        ):
            self.write_plan(name, cases)
        for index, name in enumerate("abc", start=1):
            self.write_report(f"standard-{index}", "standard", name)
        self.write_report("interactive", "interactive", "d")

    def write_plan(self, name, cases):
        cases = {case: {"ignored": False, "filter-match": {"status": "matches"}} for case in cases}
        cases["ignored"] = {"ignored": True, "filter-match": {"status": "matches"}}
        cases["excluded"] = {"ignored": False, "filter-match": {"status": "mismatch"}}
        (self.plan / f"{name}.json").write_text(json.dumps({
            "rust-suites": {"test-bin": {"binary-id": "test-bin", "testcases": cases}},
        }), encoding="utf-8")

    def write_report(self, lane, account, case, child="", binary="test-bin"):
        directory = self.root / lane
        directory.mkdir(exist_ok=True)
        rows = "".join(f'<testcase name="{name}" classname="{binary}">{child}</testcase>'
                       for name in case)
        (directory / f"{account}.xml").write_text(
            f'<testsuites tests="{len(case)}" failures="0" errors="0">'
            f'<testsuite name="{binary}" tests="{len(case)}">'
            f'{rows}'
            '</testsuite></testsuites>', encoding="utf-8",
        )

    def test_exact_disjoint_selection_passes(self):
        gate.verify(self.plan, self.root)

    def test_two_shard_experiment_still_requires_the_complete_standard_account(self):
        with self.assertRaisesRegex(ValueError, "standard account"):
            gate.verify(self.plan, self.root, standard_shards=2)
        self.write_report("standard-2", "standard", "bc")
        gate.verify(self.plan, self.root, standard_shards=2)

    def test_equal_counts_do_not_hide_wrong_account(self):
        self.write_report("standard-3", "standard", "d")
        self.write_report("interactive", "interactive", "c")
        with self.assertRaisesRegex(ValueError, "standard account"):
            gate.verify(self.plan, self.root)

    def test_wrong_binary_is_not_the_same_case(self):
        self.write_report("standard-3", "standard", "c", binary="wrong")
        with self.assertRaisesRegex(ValueError, "standard account"):
            gate.verify(self.plan, self.root)

    def test_duplicate_between_shards_fails(self):
        self.write_report("standard-3", "standard", "a")
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            gate.verify(self.plan, self.root)

    def test_nonexecution_is_not_a_pass(self):
        self.write_report("interactive", "interactive", "d", "<skipped/>")
        with self.assertRaisesRegex(ValueError, "unsuccessful"):
            gate.verify(self.plan, self.root)

    def test_expected_accounts_cannot_omit_a_selected_case(self):
        self.write_plan("selected", "abcde")
        with self.assertRaisesRegex(ValueError, "account plan"):
            gate.verify(self.plan, self.root)


if __name__ == "__main__":
    unittest.main()
