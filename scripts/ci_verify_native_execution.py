"""Verify that Windows Nextest reports execute exactly the planned tier and account split."""

import argparse
import json
from pathlib import Path
import xml.etree.ElementTree as ET


MAX_REPORT_BYTES = 16 * 1024 * 1024


def bounded(path):
    with path.open("rb") as stream:
        contents = stream.read(MAX_REPORT_BYTES + 1)
    if len(contents) > MAX_REPORT_BYTES:
        raise ValueError(f"Oversize test report: {path.name}")
    return contents


def planned(path):
    suites = json.loads(bounded(path))["rust-suites"]
    cases = set()
    for binary, suite in suites.items():
        if binary != suite["binary-id"]:
            raise ValueError(f"Unexpected binary ID: {binary}")
        for name, case in suite.get("testcases", {}).items():
            if not case["ignored"] and case["filter-match"]["status"] == "matches":
                cases.add((binary, name))
    if not cases:
        raise ValueError(f"Empty test inventory: {path.name}")
    return cases


def reported(path):
    contents = bounded(path)
    if b"<!DOCTYPE" in contents or b"<!ENTITY" in contents:
        raise ValueError("Unexpected XML declarations")
    root = ET.fromstring(contents)
    if root.tag != "testsuites" or any(root.get(k) != "0" for k in ("failures", "errors")):
        raise ValueError(f"Unsuccessful Nextest report: {path.name}")
    cases = set()
    for suite in root.findall("testsuite"):
        binary = suite.attrib["name"]
        rows = suite.findall("testcase")
        for case in rows:
            identity = (binary, case.attrib["name"])
            if (identity in cases or case.get("classname") != binary
                    or any(child.tag not in ("system-out", "system-err") for child in case)):
                raise ValueError(f"Duplicate or unsuccessful test in {path.name}: {identity}")
            cases.add(identity)
        if int(suite.attrib["tests"]) != len(rows):
            raise ValueError(f"Incomplete suite in {path.name}: {binary}")
    if not cases or int(root.attrib["tests"]) != len(cases):
        raise ValueError(f"Incomplete or empty Nextest report: {path.name}")
    return cases


def combine(groups):
    cases = set()
    for group in groups:
        if duplicate := cases & group:
            raise ValueError(f"Duplicate test across lanes: {min(duplicate)}")
        cases.update(group)
    return cases


def equivalent(expected, actual, label):
    if expected != actual:
        missing, extra = expected - actual, actual - expected
        raise ValueError(f"{label}: missing {len(missing)} (e.g. {min(missing, default=None)}), "
                         f"extra {len(extra)} (e.g. {min(extra, default=None)})")


def verify(plan, results, *, standard_shards=3):
    if standard_shards not in (2, 3):
        raise ValueError(f"Unsupported standard shard count: {standard_shards}")
    selected, standard, desktop = (planned(plan / f"{name}.json")
                                    for name in ("selected", "standard", "interactive"))
    equivalent(selected, combine((standard, desktop)), "account plan")
    completed = combine(reported(results / f"standard-{i}" / "standard.xml")
                        for i in range(1, standard_shards + 1))
    equivalent(standard, completed, "standard account")
    equivalent(desktop, reported(results / "interactive" / "interactive.xml"), "original desktop")
    print(f"Verified {len(selected)} unique passes: standard={len(standard)}, desktop={len(desktop)}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plan", type=Path, required=True)
    parser.add_argument("--results", type=Path, required=True)
    parser.add_argument("--standard-shards", type=int, choices=(2, 3), default=3)
    args = parser.parse_args()
    verify(args.plan, args.results, standard_shards=args.standard_shards)
