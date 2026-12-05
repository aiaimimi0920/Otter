"""Opt-in joint test: build the pinned offline candidate, own its listener and synthetic identities."""
import argparse
import base64
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import stat
import subprocess
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[1]
PIN = "500dcfe826acc7d7aab070998c1607266f386e75"
TEST = ("desktop::whiteboard_overlay::region::receiver::tests::"
        "synthetic_region_pixels_revoke_and_reconnect_over_candidate")


def api(port, path, body, credential=None):
    headers = {"Content-Type": "application/json"}
    if credential:
        headers["Authorization"] = credential
        headers["X-Loom-Device-Nonce"] = str(uuid.uuid4())
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
    try:
        conn.request("POST", path, json.dumps(body).encode(), headers)
        res = conn.getresponse()
        data = json.loads(res.read(1 << 20))
        if res.status not in (200, 201):
            raise RuntimeError((path, res.status, data.get("error", {}).get("code")))
        return data
    finally:
        conn.close()


def pair(port, admin, name, key):
    b64 = lambda b: base64.b64encode(b).decode("ascii")
    pending = api(port, "/v1/devices/requests", {
        "name": name, "kind": "computer", "address": "127.0.0.1",
        "publicKey": b64(key.public_key().public_bytes_raw()),
    })
    device, = [d["id"] for d in pending["pending"] if d["name"] == name]
    api(port, f"/v1/devices/{device}/approve", {}, "Bearer " + admin)
    challenge = api(port, "/v1/device-sessions/challenges", {"deviceId": device})
    nonce = str(uuid.uuid4())
    msg = "\n".join(("loom.device-session.v1", device, challenge["challengeId"],
                     challenge["challenge"], nonce)).encode()
    reply = api(port, "/v1/device-sessions", {"deviceId": device,
                "challengeId": challenge["challengeId"], "clientNonce": nonce,
                "signature": b64(key.sign(msg))})
    return device, reply["token"]


def scenario(port, admin, new_key):
    source, st = pair(port, admin, "Synthetic WARP source", new_key())
    viewer, vt = pair(port, admin, "Synthetic direct viewer", new_key())
    sid = "f13-" + uuid.uuid4().hex
    proto = "loom.live.v1"
    now = time.time_ns() // 1_000_000
    session = dict(protocolVersion=proto, sessionId=sid, sourceDeviceId=source,
                   sourceHookId="fixture:region", sourceKind="region",
                   sourceWindowIdentity=dict(windowId=sid, processId=42),
                   sourceRegion=dict(x=0, y=0, width=96, height=128), regionAnchor="screen",
                   frameStream=dict(streamId="stream:"+sid, transport="websocket_binary",
                                    endpoint="/v1/live/media", codec="raw_bgra", colorSpace="srgb",
                                    width=96, height=128, targetFps=10, maxBufferedFrames=2,
                                    keyframeInterval=1),
                   interactionCapabilities=[], observationCapabilities=[], triggerBindings=[],
                   viewerDevices=[], visibilityState="visible", captureStrategy="persistent_display_wgc",
                   renderPreservationStrategy="visible", revision=1, createdAtMs=now, lastSeenAtMs=now)
    envelope = dict(protocolVersion=proto, sessionId=sid, epoch=1, sequence=1)
    api(port, "/v1/live/sessions", dict(directViewerDeviceId=viewer, envelope=dict(envelope,
        messageType="session_start", payload=dict(session=session, requestedByDeviceId=source,
                                                 requestNonce=str(uuid.uuid4())))), "Device "+st)
    snapshot = api(port, f"/v1/live/sessions/{sid}/direct-viewer", dict(envelope=dict(envelope,
        messageType="session_ack", payload=dict(accepted=True, responderDeviceId=viewer))), "Device "+vt)
    return dict(port=port, session=sid, source=source, viewer=viewer, st=st, vt=vt, snapshot=snapshot)


def pinned_checkout(path):
    if path.absolute().drive.upper() != "C:":
        raise ValueError("the Loom fixture must be a local C: checkout")
    loom = path.resolve(strict=True)
    if loom.drive.upper() != "C:":
        raise ValueError("the Loom fixture must resolve to local C:")
    top, head = subprocess.check_output(
        ["git", "rev-parse", "--show-toplevel", "HEAD"], cwd=loom, encoding="utf-8"
    ).splitlines()
    if Path(top) != loom or head != PIN:
        raise ValueError(f"expected the root of the Loom fixture checkout at {PIN}")
    changes = subprocess.check_output(
        ["git", "--no-optional-locks", "status", "--porcelain", "--untracked-files=normal", "--", "."],
        cwd=loom)
    if changes:
        raise ValueError(f"expected a clean Loom checkout at {PIN} (including non-ignored untracked files)")
    return loom


def scratch_parent(root):
    if root.drive.upper() != "C:" or root.resolve(strict=True) != root:
        raise ValueError("the Otter fixture must be a resolved local C: checkout")
    parent = root / ".tmp"
    try:
        parent.mkdir()
    except FileExistsError:
        pass
    entry = parent.lstat()
    if (not stat.S_ISDIR(entry.st_mode) or entry.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT
            or parent.resolve(strict=True) != parent):
        raise ValueError("Otter .tmp must be an ordinary directory inside the checkout")
    return parent


def run(loom, tmp, new_key):
    build = subprocess.check_output(["cargo", "build", "--locked", "--offline", "-p", "loom-daemon",
        "--no-default-features", "--features", "runtime-defaults", "--bin", "loom-daemon",
        "--message-format=json"], cwd=loom, text=True)
    exe, = [e["executable"] for e in map(json.loads, build.splitlines()) if e.get("executable")]
    admin = secrets.token_hex(32)
    env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "PATH") if k in os.environ}
    for k in ("TEMP", "TMP", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "HOME"):
        env[k] = str(tmp)
    env.update(LOOM_DAEMON_HOST="127.0.0.1", LOOM_DAEMON_PORT="0", LOOM_DAEMON_TOKEN=admin,
               LOOM_CONFIGURATION_ROOT=str(tmp/"config"), LOOM_CONTROL_PLANE_ROOT=str(tmp/"control"),
               LOOM_RUN_STORE_PATH=str(tmp/"runs.sqlite3"))
    manifests = tmp/"manifests"
    manifests.mkdir()
    log = tmp/"fixture.log"
    with log.open("wb") as out:
        proc = subprocess.Popen([exe, "--manifest-dir", manifests], cwd=tmp, env=env,
                                stdout=out, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic()+12
            while time.monotonic() < deadline and proc.poll() is None:
                match = re.search(rb"listening on http://127\.0\.0\.1:(\d+)", log.read_bytes())
                if match:
                    break
                time.sleep(.025)
            else:
                raise RuntimeError(f"fixture listener unavailable (exit {proc.poll()})")
            fixture = scenario(int(match[1]), admin, new_key)
            child = os.environ.copy()
            child.update(OTTER_F13_FIXTURE=json.dumps(fixture), TMP=str(tmp), TEMP=str(tmp))
            subprocess.run(["cargo", "nextest", "run", "--locked", "--offline", "--workspace",
                "--manifest-path", "native/Cargo.toml", "--config-file", "native/.config/nextest.toml",
                "--profile", "ci", "--run-ignored", "only", "--no-tests=fail", "-E",
                f"test(={TEST})"], cwd=ROOT, env=child, timeout=120, check=True)
        finally:
            proc.terminate()
            proc.wait(timeout=10)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, epilog=(
        "Running the fixture requires Python cryptography with Ed25519 public_bytes_raw, "
        "cargo-nextest and both locked Cargo graphs available offline."))
    parser.add_argument("loom", type=Path, help=f"root of a separate clean local Loom checkout at {PIN}")
    args = parser.parse_args(argv)
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey
    except ImportError as exc:
        parser.error(f"the F13 fixture requires Python cryptography with Ed25519 support: {exc}")
    if not hasattr(Ed25519PublicKey, "public_bytes_raw"):
        parser.error("the F13 fixture requires cryptography with Ed25519 public_bytes_raw support")
    try:
        loom = pinned_checkout(args.loom)
        parent = scratch_parent(ROOT)
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        parser.error(str(exc))
    with tempfile.TemporaryDirectory(prefix="f13-joint-", dir=parent) as scratch:
        run(loom, Path(scratch), Ed25519PrivateKey.generate)


if __name__ == "__main__":
    main()
