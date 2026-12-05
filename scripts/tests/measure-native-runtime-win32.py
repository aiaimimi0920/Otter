"""Own a non-input desktop and read counters only for processes in this benchmark's Job."""

import ctypes as C
from ctypes import wintypes as W
from contextlib import contextmanager
import json
from pathlib import Path
import subprocess
import sys
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "native-angle"))
import build_job as job

user = C.WinDLL("user32", use_last_error=True)


def ui(name, arguments, result=W.BOOL):
    func = getattr(user, name)
    func.argtypes, func.restype = arguments, result
    return func


station = ui("GetProcessWindowStation", [], W.HANDLE)
open_station = ui("CreateWindowStationW", [W.LPCWSTR, W.DWORD, W.DWORD, C.c_void_p], W.HANDLE)
set_station = ui("SetProcessWindowStation", [W.HANDLE])
close_station = ui("CloseWindowStation", [W.HANDLE])
create_desktop = ui("CreateDesktopW", [W.LPCWSTR, W.LPCWSTR, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p], W.HANDLE)
close_desktop = ui("CloseDesktop", [W.HANDLE])
object_info = ui("GetUserObjectInformationW", [W.HANDLE, C.c_int, C.c_void_p, W.DWORD, C.c_void_p])
thread_desktop = ui("GetThreadDesktop", [W.DWORD], W.HANDLE)
get_tid = job.api("GetCurrentThreadId", [], W.DWORD)
window_pid = ui("GetWindowThreadProcessId", [W.HWND, C.POINTER(W.DWORD)], W.DWORD)
class_name = ui("GetClassNameW", [W.HWND, W.LPWSTR, C.c_int], C.c_int)
enum_callback = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
enum_windows = ui("EnumDesktopWindows", [W.HANDLE, enum_callback, W.LPARAM])
open_process = job.api("OpenProcess", [W.DWORD, W.BOOL, W.DWORD], W.HANDLE)
in_job = job.api("IsProcessInJob", [W.HANDLE, W.HANDLE, C.POINTER(W.BOOL)])
handle_count = job.api("GetProcessHandleCount", [W.HANDLE, C.POINTER(W.DWORD)])
process_times = job.api("GetProcessTimes", [W.HANDLE, *([C.POINTER(C.c_uint64)] * 4)])
process_cycles = job.api("QueryProcessCycleTime", [W.HANDLE, C.POINTER(C.c_uint64)])
system_times = job.api("GetSystemTimes", [C.POINTER(C.c_uint64)] * 3)


def host_cpu():
    idle, kernel, user = C.c_uint64(), C.c_uint64(), C.c_uint64()
    job.require(system_times(C.byref(idle), C.byref(kernel), C.byref(user)))
    return idle.value, kernel.value + user.value


def name(handle):
    buffer = C.create_unicode_buffer(256)
    job.require(object_info(handle, 2, buffer, C.sizeof(buffer), None))
    return buffer.value


def visible_station(handle):
    flags = (W.DWORD * 3)()  # USEROBJECTFLAGS: two BOOLs followed by dwFlags.
    job.require(object_info(handle, 1, flags, C.sizeof(flags), None))
    return bool(flags[2] & 1)


def identity():
    handle = job.require(station())
    return dict(station=name(handle), desktop=name(job.require(thread_desktop(get_tid()))),
                stationVisible=visible_station(handle))


@contextmanager
def private_desktop():
    # This single-purpose CLI switches only its own process station, never the input desktop.
    # Standard accounts may open the system-named non-interactive logon station without CREATEWINSTATION.
    previous = job.require(station())
    private = job.require(open_station(None, 0, 0x37F, None))
    try:
        station_name = name(private)
        if visible_station(private) or station_name.casefold() == "winsta0":
            raise RuntimeError("Refusing to benchmark on the interactive window station")
        job.require(set_station(private))
        try:
            label = "Otter.Runtime." + uuid.uuid4().hex
            handle = job.require(create_desktop(label, None, None, 0, 0xC7, None))
            try:
                yield handle, dict(station=station_name, desktop=label, stationVisible=False)
            finally:
                job.require(close_desktop(handle))
        finally:
            job.require(set_station(previous))
    finally:
        job.require(close_station(private))


def root_classes(desktop, pid):
    classes = []

    @enum_callback
    def collect(hwnd, _):
        owner = W.DWORD()
        if window_pid(hwnd, C.byref(owner)) and owner.value == pid:
            value = C.create_unicode_buffer(256)
            if class_name(hwnd, value, len(value)):
                classes.append(value.value)
        return True

    C.set_last_error(0)
    if not enum_windows(desktop, collect, 0) and C.get_last_error():
        raise C.WinError(C.get_last_error())
    return sorted(classes)


class ProcessMemory(C.Structure):
    _fields_ = [("cb", W.DWORD), ("faults", W.DWORD)] + [
        (key, C.c_size_t) for key in ("peakWS", "ws", "peakPaged", "paged", "peakNonPaged",
                                      "nonPaged", "pagefile", "peakPagefile", "private")]


memory = job.api("K32GetProcessMemoryInfo", [W.HANDLE, C.POINTER(ProcessMemory), W.DWORD])


class ProcessIds(C.Structure):
    _fields_ = [("assigned", W.DWORD), ("count", W.DWORD), ("pids", C.c_size_t * 32)]


@contextmanager
def owned_process(pid, owner):
    # A Job PID list is a snapshot. Verify the opened process still belongs to this Job before observing it.
    process = job.require(open_process(0x410, False, pid))
    try:
        member = W.BOOL()
        job.require(in_job(process, owner, C.byref(member)))
        if not member.value:
            raise RuntimeError("Job process set changed during sampling")
        yield process
    finally:
        job.require(job.close(process))


class Tree:
    def __init__(self):
        self.handle = W.HANDLE()

    def assigned(self, handle):
        # A non-interactive station already separates input and clipboard. Explicitly prohibit
        # clipboard operations as well; no clipboard API is used by this meter.
        restrictions = W.DWORD(0x2 | 0x4)
        job.require(job.set_job(handle, 4, C.byref(restrictions), C.sizeof(restrictions)))
        job.require(job.duplicate(job.current(), handle, job.current(), C.byref(self.handle), 0, False, 2))

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.handle:
            job.require(job.close(self.handle))

    def query(self, kind, value):
        job.require(job.query_job(self.handle, kind, C.byref(value), C.sizeof(value), None))
        return value

    def final(self):
        # run_job drains the tree even on timeout; this duplicated handle retains accounting for exited children.
        a = self.query(1, job.Accounting())
        limits = self.query(9, job.JobLimits())
        if a.active or not a.total or not limits.peakJob:
            raise RuntimeError("Incomplete final Job accounting")
        return dict(peakCommitBytes=limits.peakJob, cpuMs=(a.times[0] + a.times[1]) / 10000,
                    userCpu100ns=a.times[0], kernelCpu100ns=a.times[1], processCount=a.total)

    def sample(self):
        ids = self.query(3, ProcessIds())
        if not 0 < ids.count == ids.assigned <= len(ids.pids):
            raise RuntimeError("Incomplete Job PID list")
        rows = []
        for pid in sorted(ids.pids[:ids.count]):
            with owned_process(pid, self.handle) as process:
                m, handles, cycles = ProcessMemory(), W.DWORD(), C.c_uint64()
                m.cb = C.sizeof(m)
                job.require(memory(process, C.byref(m), C.sizeof(m)))
                job.require(handle_count(process, C.byref(handles)))
                ticks = [C.c_uint64() for _ in range(4)]
                job.require(process_times(process, *(C.byref(t) for t in ticks)))
                job.require(process_cycles(process, C.byref(cycles)))
                rows.append(dict(pid=pid, created100ns=ticks[0].value,
                                 cpu100ns=ticks[2].value + ticks[3].value,
                                 cpuCycles=cycles.value, privateBytes=m.private,
                                 workingSetBytes=m.ws, handles=handles.value))
        return rows


if __name__ == "__main__":
    # Exercise lpDesktop=NULL + explicit standard-handle inheritance, as used by the product watchdog.
    if sys.argv[1:] == ["--child"]:
        print(json.dumps(identity()))
    elif sys.argv[1:] == ["--parent"]:
        child = subprocess.run([sys.executable, "-I", "-B", __file__, "--child"],
                               stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=10)
        print(json.dumps([identity(), json.loads(child.stdout)]))
    else:
        raise SystemExit("Internal desktop inheritance probe only")
