"""Measure one non-interactive Windows development command without editing source."""

import ctypes as C
import json
import os
from pathlib import Path
import sys
import time

if sys.platform == "win32":
    sys.path.insert(0, str(Path(__file__).resolve().parent / "native-angle"))
    import build_job as job

SCENARIOS = ("cold", "noop", "ui", "test", "ocr", "core", "exe", "host", "updater", "reuse", "full")
USAGE = "measure-native-iteration.py {" + ",".join(SCENARIOS) + "} [--low-load] -- PROGRAM [ARG ...]"


def executable(name):
    # Resolve only local executable files, never batch files or implicit CWD lookups.
    path = Path(name)
    if not name or path.suffix.lower() not in ("", ".exe"):
        raise ValueError("Expected an executable")
    if not path.suffix:
        path = path.with_suffix(".exe")
    if path.is_absolute():
        candidates = [path]
    elif path.name == str(path) and not path.drive:
        candidates = (Path(directory) / path for directory in os.get_exec_path())
    else:
        raise ValueError("Expected an executable name or absolute path")
    for candidate in candidates:
        if candidate.drive.upper() != "C:" or not candidate.is_absolute() or not candidate.is_file():
            continue
        resolved = candidate.resolve(strict=True)
        if resolved.drive.upper() == "C:" and resolved.suffix.lower() == ".exe":
            return str(resolved)
    raise FileNotFoundError("Local executable not found")


def measure(arguments, report, guard=None):
    # Reuse the existing suspended launch, restricted handle inheritance, and
    # kill-on-close lifetime. The extra non-inheritable handle retains totals
    # after run_job has drained all children (including short-lived linkers).
    retained = job.W.HANDLE()

    def assigned(handle):
        job.require(job.duplicate(job.current(), handle, job.current(), C.byref(retained), 0, False, 2))

    try:
        result = job.run_job(
            [executable(arguments[0]), *arguments[1:]], Path.cwd(), os.environ,
            sys.stdout, sys.stderr, timeout=90 * 60, max_log=sys.maxsize, on_assigned=assigned,
            on_poll=(lambda _: guard.observe(retained)) if guard else None,
        )
        report.update(status=result["status"], exitCode=result["exitCode"])
        if guard:
            guard.observe(retained, final=True)
        accounting, limits = job.Accounting(), job.JobLimits()
        for kind, record in ((1, accounting), (9, limits)):
            job.require(job.query_job(retained, kind, C.byref(record), C.sizeof(record), None))
        if accounting.active or not accounting.total or not limits.peakJob:
            raise OSError("Incomplete process tree accounting")
        # Cumulative user + kernel time, not wall time or machine-wide utilization.
        report.update(cpuSeconds=sum(accounting.times[:2]) / 10_000_000,
                      peakCommitBytes=limits.peakJob, processCount=accounting.total)
    finally:
        if retained:
            job.require(job.close(retained))


def main(args):
    if args == ["--help"]:
        print(USAGE)
        return 0
    quiet = args[1:2] == ["--low-load"]
    if quiet and args[0] in ("test", "reuse"):
        args = [args[0], *args[2:]]
    if sys.platform != "win32" or len(args) < 3 or args[0] not in SCENARIOS or args[1] != "--":
        print("Windows only: " + USAGE, file=sys.stderr)
        return 2
    start = None
    report = dict(scenario=args[0], exitCode=None, cpuSeconds=None, peakCommitBytes=None, processCount=None)
    try:
        guard = None
        if quiet:
            sys.path.insert(0, str(Path(__file__).resolve().parent / "dev"))
            from iteration_load import LoadGuard
            guard = LoadGuard(report)
            guard.admit()
        start = time.perf_counter()
        measure(args[2:], report, guard)
    except KeyboardInterrupt:
        report.update(status="interrupted")
        return 130
    except (OSError, ValueError) as error:
        # Never echo command arguments, environment or exception text in the receipt.
        report.update(error=type(error).__name__, winError=getattr(error, "winerror", None))
        if report["exitCode"] is None:
            timed_out = start is None and isinstance(error, TimeoutError)
            report.update(status="admission-timeout" if timed_out else "measurement-failed")
            return 125
        report["metricsUnavailable"] = True
    finally:
        report["wallSeconds"] = None if start is None else round(time.perf_counter() - start, 6)
        # Keep a complete JSON line even if the child omitted a trailing newline.
        print("\n" + json.dumps(report, separators=(",", ":")), flush=True)
    # The Windows exit status is a DWORD; SystemExit accepts a signed C int.
    if quiet and report["exitCode"] == 0 and (not report["lowLoad"] or report.get("metricsUnavailable")):
        return 125
    return C.c_int32(report["exitCode"]).value


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
