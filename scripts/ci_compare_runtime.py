"""Compare startup coverage for two launch modes using the same actual EXE."""
import json
from pathlib import Path
import re
import sys


CASES = (
    "workspace-check", "pinned-session-check", "smoke-disabled",
    "pin-missing-image", "unknown-option",
)


def coverage(receipt):
    rows = receipt["checks"]
    if tuple(row["label"] for row in rows) != CASES:
        raise ValueError("Incomplete startup probe coverage")
    for row, expected in zip(rows, (0, 0, 1, 1, 1), strict=True):
        if (row["status"] != "exited" or row["exitCode"] != expected
                or row["expectedExitCode"] != expected or row["markerFound"] is not True
                or row["missingMarkers"] != []
                or row["timeoutSeconds"] != (60 if expected == 0 else 15)
                or (expected == 0 and (row["sessionFixtureResidues"] != 0
                                       or row["workspaceUnwritten"] is not True))
                or (row["label"] == "pinned-session-check" and row["sourceUnchanged"] is not True)):
            raise ValueError(f"Unverified startup probe: {row['label']}")
    resident = receipt.get("residentStartup", {})
    if (resident.get("status") != "cancelled" or resident.get("exitCode") != 1460
            or resident.get("timeoutSeconds") != 30 or resident.get("workspaceReady") is not True
            or resident.get("privateDesktop") is not True):
        raise ValueError("Unverified startup probe: resident-startup")
    keys = ("label", "timeoutSeconds", "expectedExitCode", "status", "exitCode",
            "markerFound", "missingMarkers", "sessionFixtureResidues",
            "workspaceUnwritten", "sourceUnchanged")
    return [{key: row.get(key) for key in keys} for row in rows]


def compare(direct, archive):
    if (direct["inputKind"] != "verified-candidate" or direct["archiveSha256"] is not None
            or archive["inputKind"] != "verified-archive"
            or not re.fullmatch(r"[a-f0-9]{64}", archive["archiveSha256"])
            or not re.fullmatch(r"[a-f0-9]{64}", direct["executableSha256"])
            or direct["executableSha256"] != archive["executableSha256"]
            or not re.fullmatch(r"[a-f0-9]{64}", direct["hoverDllSha256"])
            or direct["hoverDllSha256"] != archive["hoverDllSha256"]
            or coverage(direct) != coverage(archive)):
        raise ValueError("Direct and ZIP startup verification are not equivalent")


if __name__ == "__main__":
    direct, archive = (json.loads(Path(path).read_text(encoding="utf-8")) for path in sys.argv[1:])
    compare(direct, archive)
    print(f"Identical Release EXE/DLL and all {len(CASES) + 1} startup contracts verified in both launch modes.")
