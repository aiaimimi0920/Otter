"""Verify exact attempts and reject inactive or cross-commit release evidence."""
import importlib.util
from pathlib import Path
import unittest


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("verified", ROOT / "scripts/ci_verified_product.py")
GATE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(GATE)
SHA = "a" * 40


def job(name, *steps):
    return dict(name=name, conclusion="success",
                steps=[dict(name=step, conclusion="success") for step in steps])


class VerifiedProductTests(unittest.TestCase):
    def setUp(self):
        repository = dict(full_name=GATE.REPO)
        self.run = dict(id=19, run_attempt=3, head_sha=SHA, head_branch="main", event="push",
                        status="completed", conclusion="success", repository=repository, head_repository=repository)
        self.jobs = [
            job("build-windows-exe", "Require the selected gates"),
            job("build-windows-candidate", *GATE.PRODUCT_CHECKS, GATE.FULL_TEST, GATE.FULL_DOC,
                GATE.STARTUP, GATE.STARTUP_RECEIPT),
        ]
        self.query = f"workflows/{GATE.PRODUCT}/runs?branch=main&event=push&head_sha={SHA}&status=success&per_page=100"

    def read(self, path):
        if path == self.query:
            return dict(workflow_runs=[self.run])
        self.assertEqual(path, "runs/19/attempts/3/jobs?per_page=100")
        return dict(total_count=len(self.jobs), jobs=[
            dict(dict(head_sha=SHA, run_id=19, run_attempt=3), **entry) for entry in self.jobs
        ])

    def test_exact_attempt_with_all_expected_product_steps(self):
        self.assertEqual(GATE.product_evidence(SHA, True, self.read), dict(runId=19, attempt=3, tier="full"))
        for field, failure in (
            ("head_sha", "b" * 40), ("head_branch", "feature"), ("event", "workflow_dispatch"),
            ("head_repository", dict(full_name="another/Otter")), ("run_attempt", 0), ("status", "in_progress"),
        ):
            with self.subTest(field=field):
                old = self.run[field]
                self.run[field] = failure
                with self.assertRaises(ValueError):
                    GATE.product_evidence(SHA, True, self.read)
                self.run[field] = old
        for step in self.jobs[1]["steps"]:
            with self.subTest(skipped=step["name"]):
                step["conclusion"] = "skipped"
                with self.assertRaises(ValueError):
                    GATE.product_evidence(SHA, True, self.read)
                step["conclusion"] = "success"

    def test_slim_never_fills_a_full_requirement(self):
        self.jobs[1] = job("build-windows-candidate", *GATE.PRODUCT_CHECKS, GATE.SLIM_TEST,
                           GATE.STARTUP, GATE.STARTUP_RECEIPT)
        self.assertEqual(GATE.product_evidence(SHA, False, self.read)["tier"], "slim")
        with self.assertRaises(ValueError):
            GATE.product_evidence(SHA, True, self.read)

    def test_job_from_another_attempt_cannot_satisfy_gate(self):
        self.jobs[1]["run_attempt"] = 2
        with self.assertRaisesRegex(ValueError, "Unrelated job"):
            GATE.product_evidence(SHA, True, self.read)

    def test_legacy_requires_same_attempt_package_and_actual_promotion(self):
        self.jobs[1] = job("build-windows-candidate", *GATE.PRODUCT_CHECKS, GATE.FULL_TEST, GATE.FULL_DOC, GATE.PACKAGE)
        with self.assertRaises(ValueError):
            GATE.product_evidence(SHA, True, self.read)
        self.jobs[0] = job("build-windows-exe", "Require the selected gates", GATE.UPLOAD)
        self.assertTrue(GATE.product_evidence(SHA, True, self.read)["legacyPackage"])

    def distributed_jobs(self):
        self.jobs = [
            job("build-windows-exe", "Require the selected gates", GATE.COVERAGE),
            job("windows-release", GATE.PRODUCT_CHECKS[0], GATE.RELEASE_SUPPLY_CHAIN,
                GATE.STARTUP, GATE.STARTUP_RECEIPT),
            *(job(lane, GATE.PRODUCT_CHECKS[0], GATE.LANE_SUPPLY_CHAIN, GATE.LANE_TEST, GATE.LANE_UPLOAD)
              for lane in GATE.NATIVE_LANES),
        ]
        self.jobs[-1]["steps"].extend(dict(name=name, conclusion="success") for name in
                                      (*GATE.PRODUCT_CHECKS[1:], "Upload the unsharded inventory", GATE.LANE_FULL_DOC))

    def test_distributed_attempt_requires_each_job_and_actual_coverage_proof(self):
        self.distributed_jobs()
        self.assertEqual(GATE.product_evidence(SHA, True, self.read), dict(runId=19, attempt=3, tier="full"))
        for index, entry in enumerate(self.jobs.copy()):
            with self.subTest(missing_job=entry["name"]):
                self.jobs.pop(index)
                with self.assertRaises(ValueError):
                    GATE.product_evidence(SHA, True, self.read)
                self.jobs.insert(index, entry)
            for step in entry["steps"]:
                with self.subTest(job=entry["name"], skipped_step=step["name"]):
                    step["conclusion"] = "skipped"
                    with self.assertRaises(ValueError):
                        GATE.product_evidence(SHA, True, self.read)
                    step["conclusion"] = "success"

    def test_distributed_slim_only_accepts_an_explicitly_skipped_doctest(self):
        self.distributed_jobs()
        full = self.jobs[-1]["steps"].pop()
        with self.assertRaises(ValueError):
            GATE.product_evidence(SHA, False, self.read)
        full["conclusion"] = "skipped"
        self.jobs[-1]["steps"].append(full)
        self.assertEqual(GATE.product_evidence(SHA, False, self.read)["tier"], "slim")
        with self.assertRaises(ValueError):
            GATE.product_evidence(SHA, True, self.read)

    def test_manual_candidate_requires_source_proof_zip_verification_and_upload(self):
        self.query = self.query.replace(GATE.PRODUCT, GATE.CANDIDATE).replace("event=push", "event=workflow_dispatch")
        self.run["event"] = "workflow_dispatch"
        self.jobs = [job("source", "Require exact main-push product evidence"),
                     job("candidate", GATE.PACKAGE, GATE.UPLOAD)]
        self.assertEqual(GATE.candidate_evidence(SHA, self.read), dict(runId=19, attempt=3))
        for entry in self.jobs:
            for step in entry["steps"]:
                with self.subTest(job=entry["name"], step=step["name"]):
                    step["conclusion"] = "skipped"
                    with self.assertRaisesRegex(ValueError, "No qualifying manually verified"):
                        GATE.candidate_evidence(SHA, self.read)
                    step["conclusion"] = "success"


if __name__ == "__main__":
    unittest.main()
