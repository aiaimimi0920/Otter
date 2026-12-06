"""The Windows coverage gate rejects dropped, swapped and duplicated tests."""

import json
from pathlib import Path
import sys
import tempfile
import unittest
from xml.etree import ElementTree

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ci_verify_native_execution as gate


class CoverageTests(unittest.TestCase):
    BINARY = "otter-native::integration"
    A = "startup::check"
    B = "workspace::check"
    C = "workspace::restore"
    D = "desktop::render"

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.plan = self.root / "plan"
        self.plan.mkdir()
        for name, cases in (
            ("selected", (self.A, self.B, self.C, self.D)),
            ("standard", (self.A, self.B, self.C)),
            ("interactive", (self.D,)),
        ):
            self.write_plan(name, cases)
        self.write_report("standard-1", "standard", self.A)
        self.write_report("standard-2", "standard", self.B, self.C)
        self.write_report("interactive", "interactive", self.D)

    def write_plan(self, name, cases):
        cases = {case: {"ignored": False, "filter-match": {"status": "matches"}} for case in cases}
        cases["ignored"] = {"ignored": True, "filter-match": {"status": "matches"}}
        cases["excluded"] = {"ignored": False, "filter-match": {"status": "mismatch"}}
        (self.plan / f"{name}.json").write_text(json.dumps({
            "rust-suites": {self.BINARY: {"binary-id": self.BINARY, "testcases": cases}},
        }), encoding="utf-8")

    def write_report(self, lane, account, *cases, child=None, binary=BINARY):
        directory = self.root / lane
        directory.mkdir(exist_ok=True)
        counts = {"tests": str(len(cases))}
        report = ElementTree.Element("testsuites", counts, failures="0", errors="0")
        suite = ElementTree.SubElement(report, "testsuite", counts, name=binary)
        for name in cases:
            case = ElementTree.SubElement(suite, "testcase", name=name, classname=binary)
            if child is not None:
                ElementTree.SubElement(case, child)
        ElementTree.ElementTree(report).write(directory / f"{account}.xml", encoding="utf-8")

    def verify(self):
        gate.verify(self.plan, self.root, standard_shards=2)

    def test_exact_disjoint_selection_passes_with_two_or_three_standard_shards(self):
        self.verify()
        self.write_report("standard-2", "standard", self.B)
        self.write_report("standard-3", "standard", self.C)
        gate.verify(self.plan, self.root, standard_shards=3)

    def test_incomplete_standard_account_fails_even_if_the_desktop_report_passes(self):
        self.write_report("standard-2", "standard", self.B)
        with self.assertRaisesRegex(ValueError, "standard account"):
            self.verify()

    def test_equal_counts_do_not_hide_wrong_account(self):
        self.write_report("standard-2", "standard", self.B, self.D)
        self.write_report("interactive", "interactive", self.C)
        with self.assertRaisesRegex(ValueError, "standard account"):
            self.verify()

    def test_wrong_binary_is_not_the_same_case(self):
        self.write_report("standard-2", "standard", self.B, self.C, binary="wrong")
        with self.assertRaisesRegex(ValueError, r"standard account: missing 2 .*extra 2 .*'wrong'"):
            self.verify()

    def test_duplicate_between_shards_fails(self):
        self.write_report("standard-2", "standard", self.B, self.C, self.A)
        with self.assertRaisesRegex(ValueError, "Duplicate test across lanes"):
            self.verify()

    def test_nonexecution_is_not_a_pass(self):
        self.write_report("interactive", "interactive", self.D, child="skipped")
        with self.assertRaisesRegex(ValueError, "unsuccessful"):
            self.verify()

    def test_report_rows_must_have_unique_identities_and_match_declared_counts(self):
        path = self.root / "standard-2" / "standard.xml"
        for target, key, value, expected in (
            ("testcase", "classname", "wrong", "Duplicate or unsuccessful test"),
            ("testcase", "name", self.C, "Duplicate or unsuccessful test"),
            ("testsuite", "tests", "1", "Incomplete suite"),
            ("testsuites", "tests", "1", "Incomplete or empty Nextest report"),
        ):
            with self.subTest(target=target, key=key):
                self.write_report("standard-2", "standard", self.B, self.C)
                report = ElementTree.parse(path)
                root = report.getroot()
                row = root if target == root.tag else next(root.iter(target))
                row.set(key, value)
                report.write(path, encoding="utf-8")
                with self.assertRaisesRegex(ValueError, expected):
                    self.verify()

    def test_expected_accounts_cannot_omit_a_selected_case(self):
        self.write_plan("selected", (self.A, self.B, self.C, self.D, "startup::forgotten"))
        with self.assertRaisesRegex(ValueError, "account plan"):
            self.verify()


if __name__ == "__main__":
    unittest.main()
