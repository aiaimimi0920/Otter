"""Compare trusted local Otter Release EXEs in interleaved rounds without touching the user's desktop."""

import argparse
from datetime import datetime, timezone
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import statistics
import struct
import sys
import tempfile
import time
import zlib

ROOT = Path(__file__).resolve().parents[2]
WIN_PATH = Path(__file__).with_name("measure-native-runtime-win32.py")
SPEC = importlib.util.spec_from_file_location("runtime_meter_win32", WIN_PATH)
win = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(win)
SCENES = ("workspace-check", "session-check", "resident-idle")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def write(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def product(path, expected):
    path = path.resolve(strict=True)
    # Historical baselines still use the previous executable name.
    if path.drive.upper() != "C:" or path.name.casefold() not in ("otter.exe", "otter-native.exe"):
        raise ValueError("An explicit local C: Otter executable is required")
    if not expected or not re.fullmatch(r"[a-fA-F0-9]{64}", expected) or digest(path) != expected.lower():
        raise ValueError(f"Executable SHA-256 mismatch: {path}")
    return dict(path=str(path), sha256=expected.lower(), bytes=path.stat().st_size)


def fixture(root):
    # 1080p opaque RGB image, 960x540 displayed pin. PNG encoding and disk verification are outside timing.
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    assets = root / "assets"
    assets.mkdir()
    image = assets / "synthetic.png"
    width, height = 1920, 1080
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    line = bytes(c for x in range(width) for c in (x % 256, (x // 8) % 256, 91))
    pixels = (b"\0" + line) * height
    image.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
                      + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))
    session = root / "session.json"
    write(session, {"stickers": [dict(id="runtime-image", x=32, y=32, w=960, h=540,
                                      src=str(image), filePath=str(image))], "links": [],
                    "otterNativeCoordinateSpace": dict(version=1, origin=[0, 0], scale=1)})
    return (session, image), ["--session", str(session), "--session-assets", str(assets), "--session-check"]


def env_for(work, idle=False):
    temp, profile, home = work / "temp", work / "profile", work / "home"
    local, roaming = home / "AppData/Local", home / "AppData/Roaming"
    for path in (temp, profile, local, roaming):
        path.mkdir(parents=True)
    if idle:
        # A fresh profile with an explicit pause keeps local HTTP discovery from running in the resident loop.
        write(profile / "loom-autoconnect-paused.json", dict(paused=True, origin="https://127.0.0.1"))
    system = Path(os.environ["SystemRoot"]).resolve(strict=True)
    if system.drive.upper() != "C:":
        raise ValueError("Expected Windows on local C:")
    return dict(SystemRoot=str(system), WINDIR=str(system), SystemDrive=system.drive, PATH=str(system / "System32"),
                TEMP=str(temp), TMP=str(temp), USERPROFILE=str(home), LOCALAPPDATA=str(local), APPDATA=str(roaming),
                OTTER_NATIVE_PROFILE_DIR=str(profile), OTTER_ENABLE_LOOM_OTTER="0")


class Idle:
    def __init__(self, desktop, tree, seconds):
        self.desktop, self.tree, self.seconds = desktop, tree, seconds
        self.ready_at = None
        self.samples = []
        self.complete = False

    def poll(self, pid):
        now = time.perf_counter()
        if self.ready_at is None or not self.samples or now - self.samples[-1]["time"] >= 0.45:
            classes = win.root_classes(self.desktop, pid)
            if "Otter.Native.Workspace" not in classes or "#32770" in classes:
                if self.samples:
                    raise RuntimeError(f"Lost the resident workspace or blocked in a modal dialog: {classes}")
                self.ready_at = None
                return True
            if self.ready_at is None:
                self.ready_at = now
            if now - self.ready_at < 1:
                return True
            snap = self.tree.sample()
            if len(snap) != 2 or not any(p["pid"] == pid for p in snap):
                raise RuntimeError("Expected the resident workspace process and its watchdog only")
            keys = [(p["pid"], p["created100ns"]) for p in snap]
            if self.samples and keys != [(p["pid"], p["created100ns"]) for p in self.samples[0]["processes"]]:
                raise RuntimeError("Steady-state Job membership changed")
            self.samples.append(dict(time=now, processes=snap))
            self.complete = now - self.samples[0]["time"] >= self.seconds
        return not self.complete

    def result(self):
        if not self.complete:
            raise RuntimeError("Resident sampling did not complete")
        t0 = self.samples[0]["time"]
        rows = [dict(offsetSeconds=s["time"] - t0, processes=s["processes"]) for s in self.samples]
        def totals(sample, key):
            return sum(p[key] for p in sample["processes"])

        cpu = (totals(rows[-1], "cpu100ns") - totals(rows[0], "cpu100ns")) / 10000
        cycles = totals(rows[-1], "cpuCycles") - totals(rows[0], "cpuCycles")
        total = rows[-1]["offsetSeconds"]
        fields = {key: statistics.median(totals(row, key) for row in rows)
                  for key in ("privateBytes", "workingSetBytes", "handles")}
        return dict(**fields, windowSeconds=total, windowCpuMs=cpu, windowCpuCycles=cycles,
                    oneCoreCpuPercent=cpu / (10 * total), samples=rows)


def launch(exe, arguments, work, env, identity, tree, poll=None, timeout=60):
    with (work / "stdout.log").open("xb") as out, (work / "stderr.log").open("xb") as err:
        idle0, cpu0 = win.host_cpu()
        start = time.perf_counter()
        result = win.job.run_job([str(exe), *arguments], work, env, out, err, timeout=timeout,
                                 desktop=identity["station"] + "\\" + identity["desktop"],
                                 on_poll=poll, on_assigned=tree.assigned)
        result["wallMs"] = (time.perf_counter() - start) * 1000  # Through complete Job cleanup, outside fixture/log I/O.
        idle1, cpu1 = win.host_cpu()
        result["hostBusyPercent"] = 100 * (1 - (idle1 - idle0) / (cpu1 - cpu0)) if cpu1 > cpu0 else None
        return result


def preflight(root, identity):
    work = root / "desktop-preflight"
    work.mkdir()
    with win.Tree() as tree:
        result = launch(sys.executable, ["-I", "-B", str(WIN_PATH), "--parent"], work, env_for(work),
                        identity, tree, timeout=15)
    if (result["status"] != "exited" or result["exitCode"] != 0
            or json.loads((work / "stdout.log").read_bytes()) != [identity, identity]):
        raise RuntimeError(f"Root/descendant desktop isolation not demonstrated: {work}")


def run(entry, scene, work, session_args, desktop, identity, seconds):
    work.mkdir()
    env = env_for(work, idle=scene == "resident-idle")
    with win.Tree() as tree:
        idle = Idle(desktop, tree, seconds) if scene == "resident-idle" else None
        arguments = [] if idle else (["--workspace-check"] if scene == "workspace-check" else session_args)
        result = launch(entry["path"], arguments, work, env, identity, tree,
                        poll=idle.poll if idle else None, timeout=seconds + 15 if idle else 60)
        metrics = tree.final()
    output = (work / "stdout.log").read_text(encoding="utf-8")
    errors = (work / "stderr.log").read_text(encoding="utf-8")
    if "native-emergency-watchdog: unavailable" in errors or metrics["processCount"] != 2:
        raise RuntimeError(f"Watchdog coverage incomplete: {work}")
    if idle:
        if not idle.complete or result["status"] != "cancelled" or result["exitCode"] != 1460:
            raise RuntimeError(f"Resident process did not reach its bounded observation window: {work}")
        return dict(**result, **metrics, **idle.result(), expectedJobTermination=True,
                    trayFallback="native-tray-start:" in errors)
    markers = [r"native-session-check: windows=1 annotations=0 bytes=\d+ offline=true hidden=true",
               r"native-session-render-check: paints=2 device-recreated=true"]
    markers += ([r"native-workspace-startup: loaded=false readonly=false manual-target=false"]
                if scene == "workspace-check" else [r"native-session-placement: left=32 top=32 width=960 height=540"])
    lines = output.splitlines()
    if (result["status"] != "exited" or result["exitCode"] or
            not all(any(re.fullmatch(marker, line) for line in lines) for marker in markers)
            or (work / "profile/workspace.json").exists() or any((work / "temp").glob("otter-session-fixture-*"))):
        raise RuntimeError(f"Hidden startup evidence failed: {work}")
    return dict(**result, **metrics, markersVerified=True, workspaceUnwritten=True, sessionFixtureResidues=0)


def statistics_for(records):
    summaries, paired = {}, {}
    for scene in SCENES:
        for variant in sorted({r["variant"] for r in records}):
            selection = [r for r in records if r["scene"] == scene and r["variant"] == variant]
            if not selection:
                continue
            keys = (("privateBytes", "workingSetBytes", "handles", "windowCpuMs", "windowCpuCycles", "oneCoreCpuPercent")
                    if scene == "resident-idle" else ("peakCommitBytes", "cpuMs", "wallMs"))
            summary = summaries.setdefault(scene, {})
            summary[variant] = {k: dict(median=statistics.median(r[k] for r in selection),
                                        min=min(r[k] for r in selection), max=max(r[k] for r in selection))
                                for k in keys}
        if scene in summaries and set(summaries[scene]) == {"baseline", "candidate"}:
            pairs = {r["round"]: {} for r in records if r["scene"] == scene}
            for r in records:
                if r["scene"] == scene:
                    pairs[r["round"]][r["variant"]] = r
            paired[scene] = {}
            for key in summaries[scene]["baseline"]:
                deltas = [pair["candidate"][key] - pair["baseline"][key] for pair in pairs.values()]
                pct = [100 * (p["candidate"][key] - p["baseline"][key]) / p["baseline"][key]
                       for p in pairs.values() if p["baseline"][key] != 0]
                paired[scene][key] = dict(medianDelta=statistics.median(deltas), lowerPairs=sum(d < 0 for d in deltas),
                                         equalPairs=deltas.count(0), pairCount=len(pairs),
                                         medianPercent=statistics.median(pct) if pct else None, nonzeroBasePairs=len(pct))
    return summaries, paired


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for variant in ("baseline", "candidate"):
        parser.add_argument("--" + variant, required=variant == "baseline", type=Path)
        parser.add_argument("--" + variant + "-sha256", required=variant == "baseline")
    parser.add_argument("--rounds", type=int, default=5, choices=range(5, 31), metavar="5..30")
    parser.add_argument("--idle-seconds", type=int, default=5, choices=range(2, 31), metavar="2..30")
    parser.add_argument("--scene", action="append", choices=SCENES, help="repeat to select scenes (default: all)")
    args = parser.parse_args()
    if bool(args.candidate) != bool(args.candidate_sha256):
        parser.error("--candidate and --candidate-sha256 must be supplied together")
    entries = {"baseline": product(args.baseline, args.baseline_sha256)}
    if args.candidate:
        entries["candidate"] = product(args.candidate, args.candidate_sha256)
    scenes = tuple(dict.fromkeys(args.scene or SCENES))
    base = (ROOT / ".tmp").resolve()
    if base.drive.upper() != "C:" or base.parent != ROOT:
        raise ValueError("Scratch directory must stay in the local repository")
    base.mkdir(exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="runtime-meter-", dir=base))
    print(root, flush=True)
    files, session_args = fixture(root)
    hashes = [digest(file) for file in files]
    with win.private_desktop() as (desktop, identity):
        preflight(root, identity)
        records = []
        receipt = dict(schemaVersion=2, startedUtc=datetime.now(timezone.utc).isoformat(),
                       products=entries, fixtureSha256=hashes, desktop=identity,
                       meterSha256={p.name: digest(p) for p in (Path(__file__), WIN_PATH, Path(win.job.__file__))},
                       windowsBuild=sys.getwindowsversion().build, pythonVersion=sys.version.split()[0],
                       rounds=args.rounds, idleSeconds=args.idle_seconds, scenes=scenes, records=records,
                       scope={"startup": "Warm file cache, new profile, peak committed bytes and CPU for entire Job",
                              "idle": "Non-interactive station; Explorer tray and real hotkeys are not exercised",
                              "workingSet": "Sum of resident sets, includes shared pages counted in each process",
                              "cpu": "Kernel+user accounting ticks may round to zero; cycles are not wall time"})
        for number in range(0, args.rounds + 1):
            order = tuple(entries) if number % 2 else tuple(reversed(entries))
            for scene in (scenes if number % 2 else tuple(reversed(scenes))):
                for variant in order:
                    work = root / f"{number:02}-{scene}-{variant}"
                    row = dict(round=number, scene=scene, variant=variant,
                               **run(entries[variant], scene, work, session_args, desktop, identity, args.idle_seconds))
                    write(work / "sample.json", row)
                    if number:  # First pass warms each artifact and is never part of a reported distribution.
                        records.append(row)
        if hashes != [digest(file) for file in files] or any(digest(Path(p["path"])) != p["sha256"] for p in entries.values()):
            raise RuntimeError("A product or fixture changed during the run")
        summary, paired = statistics_for(records)
        receipt.update(finishedUtc=datetime.now(timezone.utc).isoformat(), inputsUnchanged=True,
                       warmupsExcluded=1, summary=summary, pairedCandidateMinusBaseline=paired)
        write(root / "measurement.json", receipt)
        print(json.dumps(receipt["summary"]), flush=True)


if __name__ == "__main__":
    main()
