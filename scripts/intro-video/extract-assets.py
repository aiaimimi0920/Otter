"""Extract reusable mascot artwork from archive/webview-main and prepare the 48 kHz stereo studio piano soundtrack."""
import base64
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import zipfile

from prepare_score import ensure_studio_score

ASSET_IDS = ("artwork", "cutout", "star-sheet", "violet-art", "hand-skin")
ARCHIVE_REF = "archive/webview-main:docs/assets/otter-workflow-demo.zip"


def extract_from_git(repo_root: Path, out_dir: Path) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    score_target, score_version = ensure_studio_score(repo_root, out_dir)

    manifest_path = out_dir / "manifest.json"
    if manifest_path.exists():
        cached = json.loads(manifest_path.read_text(encoding="utf-8"))
        if cached.get("scoreVersion") == score_version and all(Path(p).exists() for p in cached["files"].values()):
            return cached

    raw_zip = subprocess.check_output(
        ["git", "show", ARCHIVE_REF],
        cwd=repo_root,
        stderr=subprocess.PIPE,
        timeout=60,
    )
    with zipfile.ZipFile(io.BytesIO(raw_zip)) as archive:
        html = archive.read("otter-demo.html").decode("utf-8")

    files = {}
    data_uris = {}
    for asset_id in ASSET_IDS:
        match = re.search(
            rf'id="{re.escape(asset_id)}"[^>]*href="(data:([^;]+);base64,([A-Za-z0-9+/=]+))"',
            html,
        )
        if not match:
            raise RuntimeError(f"Missing embedded image asset {asset_id!r} in {ARCHIVE_REF}")
        uri, mime, b64 = match.group(1), match.group(2), match.group(3)
        ext = mime.split("/")[-1].replace("jpeg", "jpg")
        target = out_dir / f"{asset_id}.{ext}"
        target.write_bytes(base64.b64decode(b64))
        files[asset_id] = str(target)
        data_uris[asset_id] = uri

    score_bytes = score_target.read_bytes()
    files["score"] = str(score_target)
    data_uris["score"] = "data:audio/mpeg;base64," + base64.b64encode(score_bytes).decode("ascii")

    manifest = {"scoreVersion": score_version, "files": files, "dataUris": data_uris}
    manifest_path.write_text(json.dumps(manifest), encoding="utf-8")
    return manifest


def main() -> int:
    repo_root = Path(__file__).resolve().parents[2]
    out_dir = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else (repo_root / ".tmp" / "intro-video" / "assets")
    manifest = extract_from_git(repo_root, out_dir)
    print(json.dumps({"assetDir": str(out_dir), "scoreVersion": manifest["scoreVersion"], "files": manifest["files"]}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
