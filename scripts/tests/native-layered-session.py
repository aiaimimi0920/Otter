"""Check layered session and restart entry points in separate, noninteractive EXE processes."""

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import struct


def build_job():
    path = Path(__file__).resolve().parents[1] / "native-angle/build_job.py"
    spec = importlib.util.spec_from_file_location("build_job", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.run_job


def fixture(profile):
    profile.mkdir()
    (profile / "workspace.lock").touch()
    store = profile / ".otter-pin-layers"
    store.mkdir()

    def layer(index, name, size, pixel, offset=(0, 0), hidden=False):
        data = bytes(pixel) * (size[0] * size[1])
        prefix = b"otter.pin-layer.pbgra.v1" + struct.pack("<II", *size)
        digest = hashlib.sha256(prefix + data).hexdigest()
        (store / f"{digest}.pbgra").write_bytes(data)
        return dict(id=index, name=name, size=size, offset=offset, visible=not hidden,
                    locked=hidden, opacity=255, sha256=digest)

    size = (96, 72)
    base = layer(1, "底图", size, (50, 70, 90, 255))
    patch = layer(2, "前景", (18, 12), (31, 33, 99, 128), (-3, 10))
    hidden = layer(3, "隐藏层", (8, 8), (9, 21, 33, 255), (40, 40), True)

    def pin(name, x, layers):
        return dict(id=name, x=x, y=48, w=size[0], h=size[1],
                    imageEditState={"otterNativeRasterizedFullSource": True},
                    otterNativePinLayers=dict(size=size, selected=2, layers=layers))

    # Only the second window references the hidden resource. A failed restore
    # must not publish the first window or silently flatten the second.
    workspace = dict(documentSchemaVersion=2, documentRevision=7, otterNativeLayerFormat=1,
                     stickers=[pin("left", -23, [base, patch]),
                               pin("right", 180, [base, patch, hidden])],
                     links=[], otterNativeCoordinateSpace=dict(version=1, origin=[0, 0], scale=1))
    session = profile / "workspace.json"
    session.write_text(json.dumps(workspace, ensure_ascii=False), encoding="utf-8")
    return session, store / (hidden["sha256"] + ".pbgra")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def snapshot(profile):
    return {p.relative_to(profile).as_posix(): digest(p) for p in profile.rglob("*") if p.is_file()}


def check(exe, expected, root):
    run_job = build_job()
    profile = root / "profile"
    session, hidden = fixture(profile)
    original = hidden.read_bytes()
    restart = ["--check-restart-checkpoint", "7", digest(session)]
    load = ["--session", str(session), "--session-check"]
    receipts = []

    def probe(label, args, rejection=None):
        if digest(exe) != expected:
            raise RuntimeError("Unexpected EXE digest")
        before = snapshot(profile)
        work = root / label
        work.mkdir()
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith(("LOOM_", "OTTER_"))}
        env.update(TEMP=str(work), TMP=str(work), USERPROFILE=str(work),
                   LOCALAPPDATA=str(work), APPDATA=str(work),
                   OTTER_NATIVE_PROFILE_DIR=str(profile), OTTER_ENABLE_LOOM_OTTER="0")
        out, err = work / "stdout.log", work / "stderr.log"
        with out.open("xb") as stdout, err.open("xb") as stderr:
            result = run_job([str(exe), *args], work, env, stdout, stderr, timeout=60)
        text = out.read_text(encoding="utf-8")
        error = err.read_text(encoding="utf-8")
        if rejection:
            matched = (result["exitCode"] == 1 and "Cannot restore session pin layers:" in error
                       and rejection in error
                       and "native-session-check:" not in text and "native-restart-checkpoint:" not in text)
        else:
            matched = (result["exitCode"] == 0 and "native-session-check: windows=2 " in text
                       and "offline=true hidden=true" in text
                       and "native-session-placement: left=-23 top=48 width=96 height=72" in text
                       and "native-session-render-check: paints=4 device-recreated=true" in text
                       and (args != restart or "revision=7 restored=true read-only=true" in text))
        receipt = dict(label=label, **result, profileUnchanged=snapshot(profile) == before,
                       matched=matched, expectedRejection=rejection)
        print(json.dumps(receipt), flush=True)
        if not (matched and receipt["profileUnchanged"] and result["status"] == "exited"):
            raise RuntimeError(f"Layered session check failed; see {work}")
        receipts.append(receipt)

    probe("manual", load)
    probe("restart", restart)
    # The published JSON keeps its exact revision and SHA. Check dependencies
    # even when the changed layer contributes no pixels to the visible result.
    hidden.write_bytes(bytes([original[0] ^ 1]) + original[1:])
    probe("hidden-damaged", restart, "Saved pin layer digest mismatch")
    saved = hidden.with_suffix(".unpublished")
    hidden.rename(saved)
    probe("hidden-missing", load, "os error 2")
    hidden.write_bytes(original)
    probe("recovered", restart)
    return dict(executableSha256=expected, workspaceSha256=digest(session), checks=receipts)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", required=True, type=Path)
    parser.add_argument("--sha256", required=True)
    parser.add_argument("--evidence-dir", required=True, type=Path)
    args = parser.parse_args()
    exe, root = args.exe.resolve(strict=True), args.evidence_dir.resolve()
    if exe.name.lower() != "otter-native.exe" or any(p.drive.upper() != "C:" for p in (exe, root)):
        parser.error("Use a reviewed Otter EXE and a fresh evidence directory on local C:")
    root.mkdir(parents=True, exist_ok=False)
    receipt = check(exe, args.sha256.lower(), root)
    (root / "layered-session.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
