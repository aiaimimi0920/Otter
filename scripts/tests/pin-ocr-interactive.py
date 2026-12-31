"""Expose only this test's real --pin windows for manual Windows acceptance.

python -B scripts/tests/pin-ocr-interactive.py EXE WORK_PARENT (PNG | --capture-region)
Drag with the mouse, then copy. Only text and formula formats from this child are logged.
Close the pin when finished. No input injection, clipboard writes or resident hotkeys.
"""

import argparse
import ctypes as C
from ctypes import wintypes as W
import json
import os
from pathlib import Path
import subprocess
import time
import uuid


def bind(lib, name, result, *args):
    fn = getattr(lib, name)
    fn.argtypes, fn.restype = args, result
    return fn


user = C.WinDLL('user32', use_last_error=True)
kernel = C.WinDLL('kernel32', use_last_error=True)
callback = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
enumerate_windows = bind(user, 'EnumWindows', W.BOOL, callback, W.LPARAM)
window_pid = bind(user, 'GetWindowThreadProcessId', W.DWORD, W.HWND, C.POINTER(W.DWORD))
window_class = bind(user, 'GetClassNameW', C.c_int, W.HWND, W.LPWSTR, C.c_int)
visible = bind(user, 'IsWindowVisible', W.BOOL, W.HWND)
style = bind(user, 'GetWindowLongW', W.LONG, W.HWND, C.c_int)
set_style = bind(user, 'SetWindowLongW', W.LONG, W.HWND, C.c_int, W.LONG)
set_title = bind(user, 'SetWindowTextW', W.BOOL, W.HWND, W.LPCWSTR)
sequence = bind(user, 'GetClipboardSequenceNumber', W.DWORD)
owner = bind(user, 'GetClipboardOwner', W.HWND)
open_clip = bind(user, 'OpenClipboard', W.BOOL, W.HWND)
close_clip = bind(user, 'CloseClipboard', W.BOOL)
get_clip = bind(user, 'GetClipboardData', W.HANDLE, W.UINT)
next_format = bind(user, 'EnumClipboardFormats', W.UINT, W.UINT)
format_name = bind(user, 'GetClipboardFormatNameW', C.c_int, W.UINT, W.LPWSTR, C.c_int)
lock = bind(kernel, 'GlobalLock', C.c_void_p, W.HANDLE)
size = bind(kernel, 'GlobalSize', C.c_size_t, W.HANDLE)
unlock = bind(kernel, 'GlobalUnlock', W.BOOL, W.HANDLE)


def owns(child, hwnd):
    pid = W.DWORD()
    return (hwnd and window_pid(hwnd, C.byref(pid)) and pid.value == child.pid
            and child.poll() is None)


def expose(child):
    candidates = []

    @callback
    def visit(hwnd, _):
        if owns(child, hwnd) and visible(hwnd):
            candidates.append(hwnd)
        return True

    if not enumerate_windows(visit, 0):
        raise C.WinError(C.get_last_error())
    for hwnd in candidates:
        name = C.create_unicode_buffer(128)
        window_class(hwnd, name, len(name))
        if name.value not in ('Otter.Native.Workspace', 'Otter.Native.CaptureRegion'):
            continue
        # Change shell discoverability only. Keep popup, topmost, composition and geometry.
        bits = style(hwnd, -20)
        if bits & 0x88 != 0x88 or not owns(child, hwnd):
            continue
        title = f'Otter acceptance {child.pid} {name.value}'
        if not set_title(hwnd, title) or not owns(child, hwnd):
            raise RuntimeError('Cannot label test window')
        if not set_style(hwnd, -20, (bits & ~0x80) | 0x40000):
            raise C.WinError(C.get_last_error())
        print(title, flush=True)
        if name.value == 'Otter.Native.Workspace':
            return True
    return False


def payload(fmt, encoding):
    handle = get_clip(fmt)
    length = size(handle) if handle else 0
    if not 0 < length <= 65536:
        return None
    ptr = lock(handle)
    if not ptr:
        raise C.WinError(C.get_last_error())
    try:
        data = C.string_at(ptr, length)
    finally:
        unlock(handle)
    if encoding == 'utf-16-le':
        data = data[:length - length % 2]
    return data.decode(encoding, errors='replace').partition('\0')[0]


def observe(child, previous, log):
    current = sequence()
    if current == previous or not owns(child, owner()) or not open_clip(None):
        return previous
    try:
        if not owns(child, owner()) or current != sequence():
            return previous
        formats = {}
        fmt = next_format(0)
        while fmt:
            name = C.create_unicode_buffer(128)
            if fmt == 13:
                formats['CF_UNICODETEXT'] = payload(fmt, 'utf-16-le')
            elif format_name(fmt, name, len(name)) and name.value in ('MathML', 'HTML Format'):
                formats[name.value] = payload(fmt, 'utf-8' if name.value == 'HTML Format' else 'utf-16-le')
            fmt = next_format(fmt)
    finally:
        close_clip()
    print(json.dumps(dict(pid=child.pid, sequence=current, formats=formats), ensure_ascii=False),
          file=log, flush=True)
    return current


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('exe', type=Path)
    parser.add_argument('parent', type=Path)
    sources = parser.add_mutually_exclusive_group(required=True)
    sources.add_argument('png', nargs='?', type=Path)
    sources.add_argument('--capture-region', action='store_true')
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    parent = args.parent.resolve(strict=True)
    source = args.png.resolve(strict=True) if args.png else None
    if exe.name.lower() != 'otter.exe' or any(
            p.drive.lower() != 'c:' for p in (exe, parent, source) if p):
        parser.error('Use a local C: Otter build, image and test folder')
    work = parent / ('pin-test-' + uuid.uuid4().hex)
    temp, profile, local, roaming = (work / s for s in ('temp', 'profile', 'local', 'roaming'))
    for folder in (temp, profile, local, roaming):
        folder.mkdir(parents=True)
    (profile / 'loom-autoconnect-paused.json').write_text(
        '{"paused":true,"origin":"https://127.0.0.1"}\n', encoding='utf-8')
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(('OTTER_', 'LOOM_'))}
    env.update(TEMP=str(temp), TMP=str(temp), USERPROFILE=str(work), LOCALAPPDATA=str(local),
               APPDATA=str(roaming), OTTER_NATIVE_PROFILE_DIR=str(profile), OTTER_ENABLE_LOOM_OTTER='0')
    previous = sequence()
    with (work / 'copies.jsonl').open('x', encoding='utf-8') as log:
        print(log.name, flush=True)
        child = subprocess.Popen([exe, source or '--capture-region', '--pin'], env=env, cwd=work)
        ready = False
        try:
            deadline = time.monotonic() + 1200
            while child.poll() is None:
                if time.monotonic() >= deadline:
                    raise TimeoutError('Interactive test expired')
                if not ready:
                    ready = expose(child)
                previous = observe(child, previous, log)
                time.sleep(0.1)
            return child.returncode
        finally:
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


if __name__ == '__main__':
    raise SystemExit(main())
