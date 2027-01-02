"""Optional admission and contamination checks for prebuilt Windows test runs."""

import ctypes as C
from ctypes import wintypes as W
from dataclasses import dataclass
import time

import build_job as job


class Memory(C.Structure):
    _fields_ = [("size", W.DWORD), ("load", W.DWORD), ("total", C.c_uint64),
                ("available", C.c_uint64), ("unused", C.c_uint64 * 5)]


class Process(C.Structure):
    _fields_ = [("size", W.DWORD), ("usage", W.DWORD), ("pid", W.DWORD),
                ("heap", C.c_size_t), ("module", W.DWORD), ("threads", W.DWORD),
                ("parent", W.DWORD), ("priority", W.LONG), ("flags", W.DWORD),
                ("name", W.WCHAR * 260)]


times = job.api("GetSystemTimes", [C.POINTER(C.c_uint64)] * 3)
memory_status = job.api("GlobalMemoryStatusEx", [C.POINTER(Memory)])
snapshot = job.api("CreateToolhelp32Snapshot", [W.DWORD, W.DWORD], W.HANDLE)
first = job.api("Process32FirstW", [W.HANDLE, C.POINTER(Process)])
advance = job.api("Process32NextW", [W.HANDLE, C.POINTER(Process)])


def compiling():
    handle = snapshot(2, 0)  # TH32CS_SNAPPROCESS; never open another process.
    if handle == W.HANDLE(-1).value:
        raise C.WinError(C.get_last_error())
    try:
        entry = Process(C.sizeof(Process))
        job.require(first(handle, C.byref(entry)))
        while True:
            if entry.name.casefold() in {"rustc.exe", "lld-link.exe", "cl.exe", "link.exe"}:
                return True
            if not advance(handle, C.byref(entry)):
                if C.get_last_error() != 18:  # ERROR_NO_MORE_FILES
                    raise C.WinError(C.get_last_error())
                return False
    finally:
        job.require(job.close(handle))


@dataclass(frozen=True)
class Sample:
    total: int
    idle: int
    own: int
    free: int
    compiler: bool

    def background(self, before):
        # GetSystemTimes includes idle in kernel; Job times include exited descendants.
        total = self.total - before.total
        if total <= 0 or self.idle < before.idle or self.own < before.own:
            raise OSError("Invalid CPU counters")
        return max(0., 100 * (total - (self.idle - before.idle) - (self.own - before.own)) / total)

    def ready(self):
        return not self.compiler and self.free >= 6 * 1024**3


def sample(handle=None):
    compiler = compiling()
    memory = Memory(C.sizeof(Memory))
    job.require(memory_status(C.byref(memory)))
    account = job.Accounting()
    if handle:
        job.require(job.query_job(handle, 1, C.byref(account), C.sizeof(account), None))
    idle, kernel, user = C.c_uint64(), C.c_uint64(), C.c_uint64()
    job.require(times(C.byref(idle), C.byref(kernel), C.byref(user)))
    return Sample(kernel.value + user.value, idle.value, sum(account.times[:2]),
                  memory.available, compiler)


class LoadGuard:
    def __init__(self, report):
        self.report = report
        report.update(lowLoad=False, admissionSeconds=0, compilerSeen=False, samples=0)

    def admit(self, timeout=900):
        start = time.monotonic()
        try:
            last = sample()
            quiet = []
            while time.monotonic() - start < timeout:
                time.sleep(1)  # Measure consecutive intervals, not instantaneous clock speed.
                now = sample()
                cpu = now.background(last)
                # Leave a useful, process-name-free diagnostic on admission timeout.
                self.report.update(lastAdmissionCpuPct=round(cpu, 2),
                                   lastAdmissionFreeBytes=now.free, lastAdmissionCompiler=now.compiler)
                if now.ready() and last.ready() and cpu <= 35:
                    quiet.append(round(cpu, 2))
                else:
                    quiet.clear()
                last = now
                if len(quiet) == 3 and time.monotonic() - start <= timeout:
                    self.report.update(admissionCpuPct=quiet, minFreeBytes=now.free)
                    self.start = self.last = now
                    self.last_at = time.monotonic()
                    self.peak = 0.
                    return
            raise TimeoutError("No low-load measurement window")
        finally:
            self.report["admissionSeconds"] = round(time.monotonic() - start, 6)

    def observe(self, handle, final=False):
        # Never interrupt, restart or mask a failed test because the machine got busy.
        at = time.monotonic()
        if not final and at - self.last_at < 1:
            return True
        try:
            now = sample(handle)
            self.report["compilerSeen"] |= now.compiler
            self.report["minFreeBytes"] = min(self.report["minFreeBytes"], now.free)
            self.report["samples"] += 1
            if at - self.last_at >= 0.5:
                self.peak = max(self.peak, now.background(self.last))
                self.last, self.last_at = now, at
            if final:
                avg = now.background(self.start)
                clean = (avg <= 35 and self.peak <= 55 and not self.report["compilerSeen"]
                         and self.report["minFreeBytes"] >= 6 * 1024**3 and not self.report.get("loadError"))
                self.report.update(backgroundCpuPct=round(avg, 2), peakBackgroundCpuPct=round(self.peak, 2),
                                   lowLoad=clean)
        except OSError:
            self.report["loadError"] = True
        return True
