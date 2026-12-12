"""Opt-in second Windows test process, using only an existing verified SSH alias.

Stage once per native build in a NEW disposable local C: directory on the peer.
Only the selected fixture's TLS port is forwarded; no admin or MCP read token.
"""
import hashlib
import base64
import json
import os
from pathlib import Path
import re
import subprocess as sp
import sys
import tempfile
import threading
import time

SSH = ["-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "-oConnectTimeout=6",
       "-oExitOnForwardFailure=yes", "-oForwardAgent=no"]
PROJECTION = "OTTER_PROJECTION_JOINT_INPUT"
VIEWER = "OTTER_LIVE_VIEWER_JOINT_INPUT"
DIRECT = "OTTER_LOCAL_ART_JOINT_INPUT"
CASES = {
    "native_receiver_same_loom_display_update_reopen_and_terminal": (PROJECTION,
        "updated terminal", "displayed.json updated.json terminal.json"),
    "native_receiver_same_loom_text_snapshot": (PROJECTION, "", "displayed.json"),
    "loom_pin_interaction_receiver_joint": ("pin", "run-0 run-1 run-2", "done-0 done-1 done-2"),
    "loom_visual_sender_joint": ("visual", "", ""),
    "viewer_menu_real_loom_source_input_and_release": (VIEWER,
        "viewer-release-1 viewer-phase-2 viewer-release-2 viewer-stop",
        "viewer-ready.json viewer-sent-1.json viewer-released-1.json viewer-sent-2.json viewer-released-2.json viewer-complete.json"),
    "viewer_h264_real_loom_source_policy_and_pixels": (VIEWER,
        "wire-viewer-h264.json viewer-disconnect wire-viewer-media-resumed.json viewer-stop",
        "viewer-ready.json viewer-h264.json viewer-disconnected.json viewer-media-resumed.json viewer-complete.json"),
    "live_lan_joint_real_loom": (DIRECT,
        "lan-viewer-revoked lan-disabled lan-restarted.json lan-final-stop",
        "lan-direct-update.json lan-ready.json lan-revoked.json lan-stopped.json lan-restart-ready.json lan-complete.json"),
}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(1024 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()


def config():
    alias = os.environ["OTTER_PEER_SSH"]
    directory = os.environ["OTTER_PEER_ROOT"]
    require(re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_-]*", alias), "expected SSH alias")
    require(re.fullmatch(r"C:/Users/Public/nas_home/AI/GameEditor/linshi/otter-joint-[a-zA-Z0-9_-]+", directory),
            "expected a new C:/.../otter-joint-NAME scratch path")
    return alias, directory


def stage(exe):
    host, root = config()
    create = f"import pathlib;p=pathlib.Path('{root}');p.mkdir() if p.resolve()==p else exit(1)"
    sp.run(["ssh", *SSH, host, f'python -I -c "{create}"'], check=True, timeout=15)
    for source, target in [(exe, "native.exe"), (Path(__file__), "peer.py")]:
        sp.run(["scp", "-q", *SSH, str(source), f"{host}:{root}/{target}"], check=True, timeout=180)
    print("Staged test EXE SHA-256:", digest(exe))


def clean_packet(data, kind):
    # Validate independently on both machines. Never copy a config directory or forward
    # any process environment. The direct-device test has two synthetic device tokens.
    fields = {"identity", "certificate"}
    allowed = {
        "visual": {"remotePort", "loomId"},
        "pin": {"origin", "loomId", "receiver", "rounds"},
        PROJECTION: {"origin", "targetDeviceId"},
        VIEWER: {"origin", "session", "artId", "disconnectHeld"},
        DIRECT: {"request", "issuer", "start", "sourceToken", "viewerToken", "direct"},
    }
    require(set(data) <= allowed[kind] | fields and fields <= set(data), "wrong joint input")
    if kind == "visual":
        port = data["remotePort"]
    else:
        origin = data["request"]["binding"]["origin"] if kind == DIRECT else data["origin"]
        match = re.fullmatch(r"https://127\.0\.0\.1:(\d{1,5})/?", origin)
        require(match, "expected isolated loopback TLS endpoint")
        port = int(match[1])
    require(type(port) is int and 1024 <= port <= 65535, "invalid fixture port")
    return f"127.0.0.1:{port}:127.0.0.1:{port}"


def line(stream):
    raw = stream.readline(131073)
    require(raw and len(raw) <= 131072, "closed or oversized peer record")
    return json.loads(raw)


def send(stream, packet):
    stream.write(json.dumps(packet).encode("ascii") + b"\n")
    stream.flush()


def publish(root, names, name, body):
    require(name in names and len(body) <= 65536, "out-of-contract phase")
    names.remove(name)
    target = root / name
    require(not target.exists(), "phase already exists")
    pending = root / (name + ".transfer")
    with pending.open("xb") as file:
        file.write(body.encode("utf-8"))
    pending.rename(target)


def progress(root, names, stream):
    for name in list(names):
        path = root / name
        if not path.exists():
            continue
        require(not path.is_symlink() and path.stat().st_size <= 65536, "bad marker")
        payload = path.read_text(encoding="utf-8")
        if name.endswith(".json"):
            try:
                json.loads(payload)
            except json.JSONDecodeError:
                continue  # Some original markers are written directly, not renamed.
        send(stream, [name, payload])
        names.remove(name)


def desktop_runner(root, test, kind, expected, recovery):
    """Run only the hash-checked fixture in an already logged-on, limited session."""
    ps = r"""
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
if ((Get-CimInstance Win32_ComputerSystem).UserName -ne $user) { throw 'No matching interactive login' }
$name = 'OtterJoint-' + [guid]::NewGuid().ToString('N')
$principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Seconds 48) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
$action = New-ScheduledTaskAction -Execute $env:JOINT_PYTHON -Argument $env:JOINT_ARGUMENTS -WorkingDirectory $env:JOINT_WORK
$task = Register-ScheduledTask -TaskName $name -Action $action -Principal $principal -Settings $settings
try {
    Start-ScheduledTask -InputObject $task
    $until = [datetime]::UtcNow.AddSeconds(45)
    while (!(Test-Path -LiteralPath (Join-Path $env:JOINT_WORK 'exit'))) {
        if ([datetime]::UtcNow -gt $until) { throw 'Interactive joint deadline' }
        Start-Sleep -Milliseconds 50
    }
    $result = [int](Get-Content -LiteralPath (Join-Path $env:JOINT_WORK 'exit') -Raw)
} finally {
    try { Stop-ScheduledTask -InputObject $task }
    finally { Unregister-ScheduledTask -InputObject $task -Confirm:$false }
}
exit $result
"""
    script = Path(__file__).resolve()
    require(re.fullmatch(r"[\w:]+", test) and re.fullmatch(r"[a-f0-9]{64}", expected), "unsafe test name")
    require(CASES[test.split("::")[-1]][0] == kind, "fixture mismatch")
    check = (f"import hashlib,runpy;p='{script.as_posix()}';"
             f"hashlib.sha256(open(p,'rb').read()).hexdigest()=='{digest(script)}' or exit(1);"
             "runpy.run_path(p,run_name='__main__')")
    args = sp.list2cmdline(["-I", "-c", check, "--desktop", test, expected, str(int(recovery))])
    env = dict(os.environ, JOINT_PYTHON=str(Path(sys.executable).with_name("pythonw.exe")),
               JOINT_ARGUMENTS=args, JOINT_WORK=str(root))
    encoded = base64.b64encode(ps.encode("utf-16le")).decode("ascii")
    return sp.Popen(["powershell.exe", "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded],
                    env=env, stdin=sp.DEVNULL, stdout=sp.DEVNULL)


def desktop(test, expected, recovery):
    root = Path.cwd().resolve()
    base = Path(__file__).resolve().parent
    exe = base / "native.exe"
    code = 1
    try:
        require(root.parent == base and exe.resolve() == exe and digest(exe) == expected, "wrong task root or binary")
        kind = CASES[test.split("::")[-1]][0]
        env = fixture_env(root, kind, recovery == "1")
        with (root / "out").open("xb") as out, (root / "error").open("xb") as err, (root / "input.json").open("rb") as data:
            code = sp.run([exe, test, "--exact", "--ignored", "--test-threads=1", "--nocapture"],
                          stdin=data, stdout=out, stderr=err, env=env, timeout=37,
                          creationflags=sp.CREATE_NO_WINDOW).returncode
    finally:
        (root / "complete").write_text(str(code), encoding="ascii")
        (root / "complete").rename(root / "exit")


def fixture_env(root, kind, recovery):
    env = {k: v for k, v in os.environ.items() if k.upper() in {
        "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "PATH", "PATHEXT", "COMSPEC",
        "USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMFILES", "PROGRAMDATA",
    }}
    # The viewer verifies that its disposable profile is strictly below TEMP.
    env.update(TMP=str(root.parent), TEMP=str(root.parent))
    if recovery:
        env["OTTER_LIVE_MEDIA_RECOVERY_JOINT"] = "1"
    if kind not in ("pin", "visual"):
        env[kind] = str(root / "input.json")
    return env


def receiver(base):
    # Unbuffered reads cannot deadlock interpreter shutdown if a failed test leaves
    # a phase unread. The SSH pipe closes when the owning test process goes away.
    commands = sys.stdin.buffer.raw
    test, data, expected, recovery, interactive = line(commands)
    kind, incoming, outgoing = CASES[test.split("::")[-1]]
    clean_packet(data, kind)
    exe = base / "native.exe"
    require(exe.resolve() == exe and digest(exe) == expected, "peer binary mismatch")
    with tempfile.TemporaryDirectory(dir=base) as tmp:
        root = Path(tmp)
        if kind == "pin":
            require(data["rounds"] in (1, 3), "unexpected rounds")
            incoming = " ".join(f"run-{i}" for i in range(data["rounds"]))
            profile = base / ("settings-" + hashlib.sha256(data["identity"]["deviceId"].encode()).hexdigest())
            if data["receiver"] == "peer-initial":
                with profile.open("xb") as out:
                    out.write(b'{"schemaVersion":2,"foreign":{"keep":true}}')
            require(profile.is_file() and profile.resolve() == profile, "missing original peer settings")
            data.update(profile=str(profile), phases=str(root))
        file = root / "input.json"
        file.write_text(json.dumps(data), encoding="utf-8")
        if interactive:
            runner = desktop_runner(root, test, kind, expected, recovery)
        else:
            with file.open("rb") as source, (root / "out").open("xb") as out:
                runner = sp.Popen([exe, test, "--exact", "--ignored", "--test-threads=1", "--nocapture"],
                                  cwd=root, env=fixture_env(root, kind, recovery), stdin=source, stdout=out)
        with runner as child:
            try:
                inputs, outputs = incoming.split(), outgoing.split()
                # Blocking reads are isolated; all writes to the receiver use one-shot names.
                def read_phases():
                    while inputs:
                        publish(root, inputs, *line(commands))
                if inputs:
                    threading.Thread(target=read_phases, daemon=True).start()
                end = time.monotonic() + (55 if interactive else 40)
                while child.poll() is None:
                    require(time.monotonic() < end, "peer timeout")
                    progress(root, outputs, sys.stdout.buffer)
                    time.sleep(.01)
                progress(root, outputs, sys.stdout.buffer)
            finally:
                if child.poll() is None:
                    if not interactive:
                        child.kill()
                    child.wait()
        if child.returncode and (root / "error").is_file():
            error = (root / "error").read_bytes()
            where = re.findall(rb"[\w\\/-]+\.rs:\d+:\d+", error)
            print("receiver panic locations:", where[:4], file=sys.stderr)
            for pattern in [rb"0x[0-9A-Fa-f]{8}", rb"Err. value: \w+", rb"real viewer phase: [a-zA-Z .]+",
                            rb"\b[A-Z][a-zA-Z]{1,28}\((?:[A-Za-z0-9()]{1,48})",
                            rb"assertion failed: [a-zA-Z_.()!& ]+", rb"code: HRESULT\(-?\d+\)"]:
                for match in re.findall(pattern, error)[:2]:
                    print("fixture error:", match[:96], file=sys.stderr)
            if kind == VIEWER:
                # Only short, non-identifying words from the synthetic native status.
                for message in re.findall(rb'message: "([^"]+)"', error)[:2]:
                    print("viewer status:", re.findall(rb"\b[A-Za-z]{2,20}\b", message)[:20], file=sys.stderr)
            if b"pinned remote receipt" in error:
                print("remote visual receipt rejected", file=sys.stderr)
        result = (root / "out").read_bytes()
        require(not child.returncode and b"1 passed;" in result, "peer test failed or not selected")
        if kind == "visual":
            receipt = result.split(b"OTTER_MCP_JOINT=", 1)[1].splitlines()[0]
            send(sys.stdout.buffer, ["receipt", json.loads(receipt)])
        send(sys.stdout.buffer, ["done", True])


def launch(exe, test):
    host, base = config()
    kind, outgoing, incoming = CASES[test.split("::")[-1]]
    if kind in ("pin", "visual"):
        data = json.loads(sys.stdin.buffer.read(65537))
        root = Path(data.pop("phases")) if kind == "pin" else Path.cwd()
        if kind == "pin":
            data.pop("profile")
            outgoing = " ".join(f"run-{i}" for i in range(data["rounds"]))
    else:
        file = Path(os.environ[kind])
        root = file.parent
        require(file.stat().st_size <= 65536, "oversized fixture")
        data = json.loads(file.read_bytes())
    port = clean_packet(data, kind)
    check = (f"import hashlib,runpy;p='{base}/peer.py';"
             f"hashlib.sha256(open(p,'rb').read()).hexdigest()=='{digest(Path(__file__))}' or exit(1);"
             "runpy.run_path(p,run_name='__main__')")
    command = ["ssh", *SSH, "-R", port, host, f'python -I -c "{check}" --peer']
    with sp.Popen(command, stdin=sp.PIPE, stdout=sp.PIPE) as ssh:
        try:
            recovery = os.environ.get("OTTER_LIVE_MEDIA_RECOVERY_JOINT") == "1"
            interactive = os.environ.get("OTTER_PEER_INTERACTIVE") == "1"
            send(ssh.stdin, [test, data, digest(exe), recovery, interactive])
            names = outgoing.split()
            def transmit():
                while names and ssh.poll() is None:
                    progress(root, names, ssh.stdin)
                    time.sleep(.01)
            if names:
                threading.Thread(target=transmit, daemon=True).start()
            allowed = incoming.split()
            while True:
                name, body = line(ssh.stdout)
                if name == "done":
                    break
                if kind == "visual" and name == "receipt":
                    print("OTTER_MCP_JOINT=" + json.dumps(body), flush=True)
                else:
                    publish(root, allowed, name, body)
            ssh.stdin.close()
            require(ssh.wait(10) == 0, "peer did not exit cleanly")
        finally:
            if ssh.poll() is None:
                ssh.kill()


if __name__ == "__main__":
    if sys.argv[1] == "--stage":
        stage(Path(sys.argv[2]).resolve(strict=True))
    elif sys.argv[1] == "--peer":
        receiver(Path(__file__).resolve().parent)
    elif sys.argv[1] == "--desktop":
        desktop(*sys.argv[2:])
    else:
        launch(Path(sys.argv[1]), sys.argv[2])
