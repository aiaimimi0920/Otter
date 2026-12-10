"""Verify startup of a manifest-bound Release EXE and DLL in an isolated profile."""

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import zipfile
import zlib
from time import monotonic


def fixture_png():
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data)))

    width, height = 96, 72
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    pixels = (b"\0" + b"\x13\x67\xd3" * width) * height
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))


def hash_file(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def unpack_verified(package, unpacked, public_release):
    verification = json.loads((package / "archive-verification.json").read_text(encoding="utf-8-sig"))
    suffix = "" if public_release else "-internal"
    archives = list(package.glob(f"Otter-native-*-windows-x64{suffix}.zip"))
    if len(archives) != 1:
        raise ValueError("Expected one verified native package archive")
    archive = archives[0]
    archive_digest = hash_file(archive)
    if archive_digest != verification["archiveSha256"].lower() or archive.name != verification["archive"]:
        raise ValueError("Archive does not match verification")
    with zipfile.ZipFile(archive) as bundle:
        for name in bundle.namelist():
            if not (unpacked / name).resolve().is_relative_to(unpacked):
                raise ValueError("Archive entry escapes the isolated destination")
        bundle.extractall(unpacked)
    digest = hash_file(unpacked / "otter-native.exe")
    if digest.lower() != verification["executableSha256"].lower():
        raise ValueError("Extracted executable does not match archive verification")
    if not (unpacked / "otter_live_hover_hook.dll").is_file():
        raise ValueError("Native hover DLL is missing")
    return digest, archive_digest


def stage_candidate(candidate, unpacked, repo):
    # Keep the no-ZIP lane bound to the same build receipt as packaging.
    subprocess.run(["node", str(repo / "scripts/native-candidate/provenance.cjs"),
                    "verify", str(candidate), "internal"], check=True)
    receipt = json.loads((candidate / "provenance.json").read_text(encoding="utf-8"))
    digests = {entry["path"]: entry["sha256"] for entry in receipt["files"]}
    for name in ("otter-native.exe", "otter_live_hover_hook.dll"):
        relative = f"payload/{name}"
        dest = unpacked / name
        shutil.copyfile(candidate / relative, dest)
        if hash_file(dest) != digests[relative]:
            raise ValueError(f"Staged {name} does not match the candidate receipt")
    return digests["payload/otter-native.exe"], None


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def check_resident(exe, root, job):
    """Run the no-argument entry in a private desktop, not the hidden check path."""
    win = load_module("resident_win32", Path(__file__).with_name("measure-native-runtime-win32.py"))
    work = root / "resident-startup"
    temp, profile, local, roaming = (work / name for name in ("temp", "profile", "local", "roaming"))
    for path in (temp, profile, local, roaming):
        path.mkdir(parents=True)
    (profile / "loom-autoconnect-paused.json").write_text(
        '{"paused":true,"origin":"https://127.0.0.1"}\n', encoding="utf-8")
    env = {key: value for key, value in os.environ.items()
           if not key.upper().startswith(("OTTER_", "LOOM_"))}
    env.update(TEMP=str(temp), TMP=str(temp), USERPROFILE=str(work), LOCALAPPDATA=str(local),
               APPDATA=str(roaming), OTTER_NATIVE_PROFILE_DIR=str(profile), OTTER_ENABLE_LOOM_OTTER="0")
    ready_since = None
    ready = False

    def observe(pid):
        nonlocal ready_since, ready
        classes = win.root_classes(desktop, pid)
        if "Otter.Native.Workspace" not in classes or "#32770" in classes:
            ready_since = None
            return True
        now = monotonic()
        if ready_since is None:
            ready_since = now
        # Finding a window once does not prove that the normal message loop survives.
        ready = now - ready_since >= 1
        return not ready

    timeout = 30
    with win.private_desktop() as (desktop, identity):
        with (work / "stdout.log").open("xb") as out, (work / "stderr.log").open("xb") as err:
            result = job.run_job([str(exe)], work, env, out, err, timeout=timeout,
                                 desktop=identity["station"] + "\\" + identity["desktop"],
                                 on_poll=observe)
    row = dict(**result, timeoutSeconds=timeout, workspaceReady=ready, privateDesktop=True)
    print(json.dumps(dict(label="resident-startup", **row)), flush=True)
    if not ready or result["status"] != "cancelled" or result["exitCode"] != 1460:
        raise RuntimeError(f"resident-startup failed; see {work}")
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--package-dir", type=Path)
    source.add_argument("--candidate-dir", type=Path)
    parser.add_argument("--evidence-dir", required=True, type=Path)
    parser.add_argument("--public-release", action="store_true")
    args = parser.parse_args()
    if args.public_release and args.candidate_dir:
        parser.error("--public-release requires a verified package")
    repo = Path(__file__).resolve().parents[2]
    root = args.evidence_dir.resolve()
    root.mkdir(parents=True, exist_ok=False)
    unpacked = root / "unpacked"
    unpacked.mkdir()
    if args.candidate_dir:
        digest, archive_digest = stage_candidate(args.candidate_dir.resolve(strict=True), unpacked, repo)
    else:
        digest, archive_digest = unpack_verified(args.package_dir.resolve(strict=True), unpacked, args.public_release)
    exe = unpacked / "otter-native.exe"
    job = load_module("build_job", repo / "scripts/native-angle/build_job.py")
    checks = []
    assets_dir = root / "assets"
    assets_dir.mkdir()
    pin_image = assets_dir / "pinned-fixture.png"
    pin_bytes = fixture_png()
    pin_image.write_bytes(pin_bytes)
    session_file = root / "pinned-session.json"
    session_bytes = json.dumps({
        "stickers": [{
            "id": "pinned-fixture",
            "x": 32,
            "y": 32,
            "w": 96,
            "h": 72,
            "src": str(pin_image),
            "filePath": str(pin_image),
        }],
        "links": [],
        "otterNativeCoordinateSpace": {"version": 1, "origin": [0, 0], "scale": 1},
    }).encode("utf-8")
    session_file.write_bytes(session_bytes)
    # Release packages exclude development smoke modules; hidden read-only startup probes verify the actual EXE,
    # D2D drawing/device recreation and external-asset decoding, plus expected rejection of --smoke-test and invalid arguments.
    for label, arguments, expected, markers, timeout in [
        ("workspace-check", ["--workspace-check"], 0, (
            "native-workspace-startup: loaded=false readonly=false manual-target=false",
            "native-session-check: windows=1",
            "native-session-render-check: paints=2 device-recreated=true",
        ), 60),
        ("pinned-session-check", [
            "--session", str(session_file),
            "--session-assets", str(assets_dir),
            "--session-check",
        ], 0, (
            "native-session-check: windows=1",
            "native-session-render-check: paints=2 device-recreated=true",
        ), 60),
        ("smoke-disabled", ["--smoke-test"], 1, ("disabled in release builds",), 15),
        ("pin-missing-image", ["--pin"], 1, ("requires an image",), 15),
        ("unknown-option", ["--unknown-option"], 1, ("Usage:",), 15),
    ]:
        work = root / label
        work.mkdir()
        temp, profile = work / "temp", work / "profile"
        temp.mkdir()
        profile.mkdir()
        env = {key: value for key, value in os.environ.items()
               if not key.upper().startswith(("OTTER_", "LOOM_"))}
        env.update(TEMP=str(temp), TMP=str(temp), OTTER_NATIVE_PROFILE_DIR=str(profile))
        # Start only this run's staged Release EXE; the Job owner reclaims its process tree on failure or timeout.
        with (work / "stdout.log").open("xb") as out, (work / "stderr.log").open("xb") as err:
            result = job.run_job([str(exe), *arguments], work, env, out, err, timeout=timeout)
        output = (work / ("stdout.log" if expected == 0 else "stderr.log")).read_text(encoding="utf-8")
        missing = [marker for marker in markers if marker not in output]
        row = dict(label=label, **result, timeoutSeconds=timeout,
                   expectedExitCode=expected, markerFound=not missing, missingMarkers=missing)
        if expected == 0:
            row["sessionFixtureResidues"] = len(list(temp.glob("otter-session-fixture-*")))
            row["workspaceUnwritten"] = not (profile / "workspace.json").exists()
        if label == "pinned-session-check":
            row["sourceUnchanged"] = (pin_image.is_file() and pin_image.read_bytes() == pin_bytes
                                      and session_file.is_file()
                                      and session_file.read_bytes() == session_bytes)
        checks.append(row)
        print(json.dumps(row), flush=True)
        if (result["exitCode"] != expected or result["status"] != "exited"
                or missing or row.get("sessionFixtureResidues", 0)
                or not row.get("workspaceUnwritten", True)
                or not row.get("sourceUnchanged", True)):
            raise RuntimeError(f"{label} failed; see {work}")
    resident = check_resident(exe, root, job)
    receipt = dict(executableSha256=digest, archiveSha256=archive_digest,
                   hoverDllSha256=hash_file(unpacked / "otter_live_hover_hook.dll"),
                   inputKind="verified-archive" if args.package_dir else "verified-candidate",
                   unpackedProduct=str(exe), checks=checks, residentStartup=resident,
                   visibleMenuTested=False)
    (root / "runtime.json").write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
