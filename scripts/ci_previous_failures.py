"""Plan an optional warm-up from the preceding main push; never select the normal gate."""
import json
import os
import re
import urllib.request
from ci_verified_product import NATIVE_LANES


ROOT = "https://api.github.com/repos/aiaimimi0920/Otter/actions"
LIMIT = 32 * 1024 * 1024
# Only accept native Nextest status/summary lines, not arbitrary shell expressions.
FAILED = re.compile(
    r"^\S+Z\s+(?:FAIL|TIMEOUT|LEAK-FAIL)\s+\[[^\]\r\n]+\]\s+"
    r"\(\s*\d+/\d+\)\s+([A-Za-z0-9_:-]+)\s+([A-Za-z0-9_:]+)\s*$", re.M)


class Redirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, url):
        if not url.startswith("https://"):
            raise ValueError("Unexpected log redirect")
        redirected = super().redirect_request(req, fp, code, msg, headers, url)
        if redirected:
            redirected.remove_header("Authorization")
        return redirected


def fetch(path):
    request = urllib.request.Request(f"{ROOT}/{path}", headers={
        "User-Agent": "Otter-CI", "Authorization": "Bearer " + os.environ["GH_TOKEN"]})
    with urllib.request.build_opener(Redirect()).open(request, timeout=30) as response:
        raw = response.read(LIMIT + 1)
    if len(raw) > LIMIT:
        raise ValueError("Prior log too large")
    return raw


def filter_for(log):
    # The original-desktop runner uses SGR colors; redirected standard-user logs do not.
    names = sorted(set(FAILED.findall(re.sub(r"\x1b\[[0-9;]*m", "", log))))
    result = " | ".join(f"(binary_id(={binary}) & test(={name}))" for binary, name in names)
    # A huge or unrepresentable prior selection is not a reason to skip the normal suite.
    return result if len(result) <= 12000 else ""


def previous(sha, read=fetch):
    if not re.fullmatch(r"[0-9a-f]{40}", sha) or sha == "0" * 40:
        return ""
    runs = json.loads(read(f"workflows/build-otter-exe.yml/runs?branch=main&event=push&head_sha={sha}&per_page=1"))
    for run in runs["workflow_runs"][:1]:
        if (run["conclusion"] != "failure" or run["head_sha"] != sha or run["head_branch"] != "main"
                or run["event"] != "push" or type(run["id"]) is not int):
            continue
        jobs = json.loads(read(f"runs/{run['id']}/jobs?filter=latest"))
        eligible = [
            job["id"] for job in jobs["jobs"]
            if job["name"] in ("build-windows-candidate", *NATIVE_LANES)
            and job["conclusion"] == "failure" and type(job["id"]) is int
        ]
        if len(eligible) > len(NATIVE_LANES) + 1 or len(set(eligible)) != len(eligible):
            raise ValueError("Unexpected failed native job inventory")
        # Retest the union and deduplicate, including failures from the previous
        # preflight before distribution. Ignore Release-only and other failures.
        return filter_for("\n".join(read(f"jobs/{ident}/logs").decode("utf-8-sig", errors="replace")
                                    for ident in eligible))
    return ""


if __name__ == "__main__":
    try:
        expr = previous(os.environ.get("BEFORE_SHA", ""))
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"Previous test evidence unavailable ({type(error).__name__}); running normal gates.")
        expr = ""
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"filter={expr}\n")
