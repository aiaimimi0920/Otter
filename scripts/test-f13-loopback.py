"""Opt-in joint test: build the pinned offline candidate, own its listener and synthetic identities."""
import argparse
import base64
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import tempfile
import time
import uuid

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

ROOT = Path(__file__).resolve().parents[1]
PIN = "2b6901be854c17747ad7af66dbc339720639692b"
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


def pair(port, admin, name):
    key = Ed25519PrivateKey.generate()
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


def scenario(port, admin):
    source, st = pair(port, admin, "Synthetic WARP source")
    viewer, vt = pair(port, admin, "Synthetic direct viewer")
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


def run(loom, tmp):
    if (subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=loom, text=True).strip() != PIN
            or subprocess.check_output(["git", "status", "--porcelain", "-uno"], cwd=loom)):
        raise RuntimeError("expected clean pinned Loom candidate")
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
            fixture = scenario(int(match[1]), admin)
            child = os.environ.copy()
            child.update(OTTER_F13_FIXTURE=json.dumps(fixture), TMP=str(tmp), TEMP=str(tmp))
            subprocess.run(["cargo", "nextest", "run", "--locked", "--offline", "--workspace",
                "--manifest-path", "native/Cargo.toml", "--config-file", "native/.config/nextest.toml",
                "--profile", "ci", "--run-ignored", "only", "--no-tests=fail", "-E",
                f"test(={TEST})"], cwd=ROOT, env=child, timeout=120, check=True)
        finally:
            proc.terminate()
            proc.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("loom", type=Path)
    parent = (ROOT/".tmp").resolve(strict=True)
    if not parent.is_relative_to(ROOT) or parent.drive.upper() != "C:":
        raise RuntimeError("fixture requires local project scratch space")
    with tempfile.TemporaryDirectory(prefix="f13-joint-", dir=parent) as scratch:
        run(parser.parse_args().loom.resolve(), Path(scratch))
