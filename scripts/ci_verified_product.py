"""Verify exact-commit Actions evidence from successful official attempts."""
import argparse
import json
import os
import re
import subprocess


REPO = "aiaimimi0920/Otter"
PRODUCT = "build-otter-exe.yml"
CANDIDATE = "windows-candidate.yml"
PRODUCT_CHECKS = (
    "Validate product versions before build setup",
    "Check repository and build-tool contracts",
    "Check native formatting",
)
FULL_TEST = "Run full native tests with the locked graph"
FULL_DOC = "Run full-tier doctests even when native tests failed"
SLIM_TEST = "Run slim native tests with the locked graph"
PACKAGE = "Build and verify the native Windows internal package"
STARTUP = "Build and start the native Windows Release payload"
STARTUP_RECEIPT = "Retain verified product startup evidence"
UPLOAD = "Upload portable Otter native package"
NATIVE_LANES = ("standard-1", "standard-2", "standard-3", "interactive")
ARCHIVE_BUILD = "Build and hash the locked workspace test archive"
ARCHIVE_UPLOAD = "Upload the exact-attempt test archive"
ARCHIVE_FULL_DOC = "Run full-tier doctests"
ARCHIVE_RESTORE = "Verify and restore the locked workspace test archive"
LANE_TEST = "Run the selected native tests with the locked graph"
LANE_UPLOAD = "Upload executed test identities"
COVERAGE = "Verify every planned test passed once in its original account"
RELEASE_SUPPLY_CHAIN = "Verify pinned third-party sources before Release compilation"
ARG_PATTERN = re.compile(r"[0-9a-f]{40}")


def api(path):
    return json.loads(subprocess.check_output(
        ["gh", "api", f"repos/{REPO}/actions/{path}"], timeout=45))


def matching_job(jobs, name):
    matches = [job for job in jobs if job.get("name") == name]
    if len(matches) != 1 or matches[0].get("conclusion") != "success":
        return None
    return matches[0]


def steps_succeeded(jobs, name, *steps):
    match = matching_job(jobs, name)
    if not match:
        return False
    names = [step["name"] for step in match.get("steps", []) if step.get("conclusion") == "success"]
    return all(names.count(step) == 1 for step in steps)


def successful_attempts(workflow, event, sha, read):
    runs = read(f"workflows/{workflow}/runs?branch=main&event={event}&head_sha={sha}&status=success&per_page=100")
    for run in runs["workflow_runs"]:
        if (run.get("head_sha") != sha or run.get("head_branch") != "main" or run.get("event") != event
                or run.get("status") != "completed" or run.get("conclusion") != "success"
                or run.get("head_repository", {}).get("full_name") != REPO
                or run.get("repository", {}).get("full_name") != REPO):
            continue
        ident, attempt = run.get("id"), run.get("run_attempt")
        if any(type(value) is not int or value < 1 for value in (ident, attempt)):
            continue
        jobs = read(f"runs/{ident}/attempts/{attempt}/jobs?per_page=100")
        if jobs.get("total_count") != len(jobs["jobs"]):
            raise ValueError(f"Incomplete job inventory for {ident}/{attempt}")
        yield dict(runId=ident, attempt=attempt), jobs["jobs"]


def distributed_tier(jobs, full_required):
    producer = "build-windows-candidate"
    if not steps_succeeded(jobs, producer, *PRODUCT_CHECKS, ARCHIVE_BUILD, ARCHIVE_UPLOAD):
        return None
    if not steps_succeeded(jobs, "build-windows-exe", COVERAGE):
        return None
    if not steps_succeeded(jobs, "windows-release", PRODUCT_CHECKS[0], RELEASE_SUPPLY_CHAIN,
                           STARTUP, STARTUP_RECEIPT):
        return None
    if not all(steps_succeeded(jobs, lane, ARCHIVE_RESTORE, LANE_TEST, LANE_UPLOAD)
               for lane in NATIVE_LANES):
        return None
    if not steps_succeeded(jobs, "interactive", "Upload the unsharded inventory"):
        return None
    doc = [step.get("conclusion") for step in matching_job(jobs, producer)["steps"]
           if step.get("name") == ARCHIVE_FULL_DOC]
    if doc == ["success"]:
        return "full"
    if doc == ["skipped"] and not full_required:
        return "slim"
    return None


def product_evidence(sha, full_required, read=api):
    for evidence, jobs in successful_attempts(PRODUCT, "push", sha, read):
        test = "build-windows-candidate"
        if not steps_succeeded(jobs, "build-windows-exe", "Require the selected gates"):
            continue
        if any(job.get("name") in NATIVE_LANES + ("windows-release",) for job in jobs):
            tier = distributed_tier(jobs, full_required)
            if tier:
                return dict(evidence, tier=tier)
            continue
        if not steps_succeeded(jobs, test, *PRODUCT_CHECKS):
            continue
        if steps_succeeded(jobs, test, FULL_TEST, FULL_DOC):
            evidence["tier"] = "full"
        elif not full_required and steps_succeeded(jobs, test, SLIM_TEST):
            evidence["tier"] = "slim"
        else:
            continue
        if steps_succeeded(jobs, test, STARTUP, STARTUP_RECEIPT):
            return evidence
        # Already-tagged history ran verified package + startup together. Do
        # not require an impossible new dispatch on old workflow revisions.
        if (steps_succeeded(jobs, test, PACKAGE)
                and steps_succeeded(jobs, "build-windows-exe", UPLOAD)):
            return dict(evidence, legacyPackage=True)
    raise ValueError(f"No qualifying main-push product attempt on {sha} (full={full_required})")


def candidate_evidence(sha, read=api):
    for evidence, jobs in successful_attempts(CANDIDATE, "workflow_dispatch", sha, read):
        if (steps_succeeded(jobs, "source", "Require exact main-push product evidence")
                and steps_succeeded(jobs, "candidate", PACKAGE, UPLOAD)):
            return evidence
    raise ValueError(f"No qualifying manually verified Windows candidate on {sha}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true")
    parser.add_argument("--require-candidate", action="store_true")
    args = parser.parse_args()
    sha = os.environ["GITHUB_SHA"]
    if os.environ.get("GITHUB_REPOSITORY") != REPO or not ARG_PATTERN.fullmatch(sha):
        raise ValueError("Expected the immutable official Actions commit")
    product = product_evidence(sha, args.full)
    candidate = None
    if args.require_candidate:
        candidate = candidate_evidence(sha)
    receipt = dict(commit=sha, product=product, manualCandidate=candidate)
    print(json.dumps(receipt))
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
        for label, evidence in [("Main-push product", product), ("Manual candidate", candidate)]:
            if evidence:
                url = f"https://github.com/{REPO}/actions/runs/{evidence['runId']}/attempts/{evidence['attempt']}"
                summary.write(f"- {label}: [{sha}]({url}) ({evidence.get('tier', 'verified ZIP')})\n")


if __name__ == "__main__":
    main()
