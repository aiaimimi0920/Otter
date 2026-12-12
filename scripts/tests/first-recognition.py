"""Isolated Windows joint gate. Inputs are disposable CI-signed Debug artifacts, never a release key."""
import argparse
from contextlib import contextmanager, ExitStack
import hashlib
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess as sp
import tempfile
import threading
import time
from urllib.parse import quote


CASE = "desktop::extension_commands::tests::ocr_joint::real_loom_ocr_button_uploads_and_commits_attachment"
PACKAGES = {
    "ocr": ("ocr", "hook.unit.image.read hook.unit.attachments.read hook.unit.attachments.write "
            "hook.overlay.render hook.notice.show hook.clipboard.write hook.external.open"),
    "text": ("text-translation", "hook.unit.attachments.read hook.unit.attachments.write loom.network.brokered"),
}
HOST = "127.0.0.1"


def check(ok, detail):
    if not ok:
        raise RuntimeError(detail)


def read(path):
    return json.loads(path.read_bytes())


def free_port():
    with socket.socket() as sock:
        sock.bind((HOST, 0))
        return sock.getsockname()[1]


def wait(process, predicate, phase, seconds=45):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        check(process.poll() is None, f"process exited before {phase}")
        if predicate():
            return
        time.sleep(.05)
    raise TimeoutError(phase)


@contextmanager
def child(command, env, root, name):
    with (root / name).open("xb") as log, sp.Popen(
        command, cwd=root, env=env, stdin=sp.DEVNULL, stdout=log, stderr=sp.STDOUT,
        creationflags=sp.CREATE_NO_WINDOW,
    ) as process:
        try:
            yield process
        except Exception:
            if name == "native.log" and process.poll() is not None:
                # The log can contain credentials. Keep only source locations before cleanup.
                locations = re.findall(rb"[\w-]+\.rs:\d+:\d+", (root / name).read_bytes())
                print("native exit", process.returncode, "locations", locations[:4], flush=True)
            raise
        finally:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=10)


@contextmanager
def serve(args, root):
    public = root / "catalog"
    public.mkdir()
    files = {"/catalog.json": public / "catalog.json"}
    entries = []
    for folder, (name, permissions) in PACKAGES.items():
        src = args.artifacts / folder
        entry, = read(src / "summary.json")["capabilities"]
        check(entry["qualifiedId"] == "neuro.official/" + name, "wrong package")
        check(sorted(entry["permissions"]) == sorted(permissions.split()), "unexpected permissions")
        entries.append(entry)
        for suffix in [".zip", ".zip.sha256", ".cdx.json", ".provenance.json"]:
            file = name + suffix
            check((src / file).resolve() == src / file, "linked artifact")
            shutil.copyfile(src / file, public / file)
            if suffix != ".zip.sha256":
                files["/" + file] = public / file
    (public / "summary.json").write_text(json.dumps({"schemaVersion": 1, "capabilities": entries}), encoding="utf-8")

    class Catalog(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.path not in files:
                self.send_error(404)
                return
            file = files[self.path]
            started = time.monotonic()
            self.connection.settimeout(20)
            self.send_response(200)
            self.send_header("Content-Length", str(file.stat().st_size))
            self.end_headers()
            with file.open("rb") as source:
                shutil.copyfileobj(source, self.wfile)
            if file.suffix == ".zip":
                print(file.name, "served_ms", round((time.monotonic() - started) * 1000), flush=True)

    with ThreadingHTTPServer((HOST, 0), Catalog) as server:
        base = f"http://{HOST}:{server.server_port}/"
        sp.run(["pwsh", "-NoProfile", "-File", "scripts/Build-LoomCapabilityCatalog.ps1",
                "-PackageRoot", public, "-BaseUrl", base, "-SigningKeyPath", args.artifacts / "test-only.json",
                "-SigningPublisherId", "neuro.official", "-AllowHttpLoopback"],
               cwd=args.loom, check=True, stdout=sp.DEVNULL, timeout=360)
        shutil.copyfile(public / "plugin-trust.json", root / "control/plugin-trust.json")
        worker = threading.Thread(target=server.serve_forever)
        worker.start()
        try:
            yield base + "catalog.json"
        finally:
            server.shutdown()
            worker.join()


def start_bridge(port, token):
    def api(path, body=None, expected=200):
        conn = http.client.HTTPConnection(HOST, port, timeout=45)
        try:
            endpoint = "/v1/" + (path if path.startswith("hook-bridge/") else "capability-plugins/" + path)
            conn.request("GET" if body is None else "POST", endpoint,
                         None if body is None else json.dumps(body),
                         {"Authorization": "Bearer " + token, "Content-Type": "application/json"})
            res = conn.getresponse()
            data = json.loads(res.read(1024 * 1024))
            check(res.status == expected, f"{path}: HTTP {res.status}, {str(data.get('code'))[:60]}")
            return data
        finally:
            conn.close()
    api("hook-bridge/start", {"port": 0})
    return api


def install(api):
    catalog = api("catalog")
    check(catalog["configured"] and len(catalog["packages"]) == 2, "wrong catalog")
    commands = lambda: api("extensions")["snapshot"]["contributions"]["commands"]
    check(not commands(), "nonempty initial catalog")
    paths = []
    for row in catalog["packages"]:
        entry = row["entry"]
        name = entry["qualifiedId"]
        check(row["compatible"], name + " incompatible")
        started = time.monotonic()
        installed = api("catalog/install", {"qualifiedId": name})
        print(name, "verified_install_ms", round((time.monotonic() - started) * 1000), flush=True)
        check(installed["supplyChainVerified"] and installed["package"]["qualifiedId"] == name, "supply chain")
        digest = {"digest": installed["package"]["digest"]}
        path = quote(name, safe="") + "/"
        paths.append(path)
        before = commands()
        api(path + "enable", digest, expected=409)
        check(commands() == before, "unapproved commands appeared")
        check(api(path + "approve", dict(digest, permissions=entry["permissions"]))["approved"], "grant")
        check(api(path + "enable", digest)["plugin"]["activeDigest"] == digest["digest"], "enable")
        check(len(commands()) > len(before), "commands not published")

    def disable():
        for path in reversed(paths):
            api(path + "disable", {})
        check(not commands(), "commands survived disable")
    return disable


def healthy(port):
    conn = http.client.HTTPConnection(HOST, port, timeout=1)
    try:
        conn.request("GET", "/health")
        return conn.getresponse().status == 200
    except (OSError, http.client.HTTPException):
        return False
    finally:
        conn.close()


def run(args, root, stack):
    print("isolated run", root.name, flush=True)
    for folder in ("control", "gate", "manifest"):
        (root / folder).mkdir()
    url = stack.enter_context(serve(args, root))
    port, model = free_port(), free_port()
    check(port != model, "port collision")
    # Do not forward developer credentials or inherit a configured model provider.
    env = {k: v for k, v in os.environ.items() if k.upper() in {
        "SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "PATH", "PATHEXT", "COMSPEC",
        "USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMFILES", "PROGRAMDATA",
    }}
    env.update(TEMP=str(root), TMP=str(root), LOOM_CONTROL_PLANE_ROOT=str(root / "control"),
               LOOM_CONFIGURATION_ROOT=str(root / "control/configuration"), LOOM_DAEMON_PORT=str(port),
               LOOM_CAPABILITY_MANIFEST_DIR=str(root / "manifest"), LOOM_DAEMON_HOST=HOST,
               LOOM_CAPABILITY_CATALOG_URL=url, LOOM_CAPABILITY_CATALOG_ALLOW_LOOPBACK="1",
               LOOM_TRANSLATION_MODE="local", LOOM_LOCAL_TRANSLATION_BASE_URL=f"http://{HOST}:{model}",
               LOOM_LOCAL_TRANSLATION_MODEL="qwen25-15b", LOOM_RUN_STORE_PATH=str(root / "control/runs.sqlite3"))
    daemon = stack.enter_context(child([args.loom / "target/debug/loom-daemon.exe", "--manifest-dir",
                                        root / "manifest"], env, root, "daemon.log"))
    manifest = root / "manifest/loom.json"
    wait(daemon, manifest.exists, "discovery")
    data = read(manifest)
    check(data["pid"] == daemon.pid and data["transport"]["baseUrl"].rstrip("/") == f"http://{HOST}:{port}",
          "wrong daemon")
    api = start_bridge(port, data["transport"]["authToken"])
    golden = read(args.fixtures / "golden/test_1.json")
    gate = root / "gate"
    probe = dict(manifest=str(manifest), image=str(args.fixtures / "test_1.png"), width=golden["sourceWidth"],
                 height=golden["sourceHeight"], expectedText=golden["expectedFullText"],
                 blocks=len(golden["expectedBlocks"]), catalogGate=str(gate), translationLocal=bool(args.model))
    if args.model:
        probe["translationRecovery"] = str(gate)
    (root / "input.json").write_text(json.dumps(probe, ensure_ascii=False), encoding="utf-8")
    otter = stack.enter_context(child([args.native, CASE, "--exact", "--ignored", "--nocapture", "--test-threads=1"],
                                      dict(env, OTTER_OCR_JOINT_INPUT=str(root / "input.json")), root, "native.log"))
    wait(otter, (gate / "connected").exists, "connected")
    disable = install(api)
    (gate / "enabled").touch()
    if args.model:
        wait(otter, (gate / "failed").exists, "OCR retained", 100)
        started = time.monotonic()
        server = stack.enter_context(child([args.artifacts / "llama/llama-server.exe", "-m", args.model,
                                            "--host", HOST, "--port", str(model), "-a", "qwen25-15b",
                                            "-t", "4", "-c", "4096", "-np", "1"], env, root, "inference.log"))
        wait(server, lambda: healthy(model), "inference", 42)
        print("model_ready_ms", round((time.monotonic() - started) * 1000), flush=True)
        (gate / "ready").touch()
    wait(otter, (gate / "recognized").exists, "recognition", 100)
    disable()
    (gate / "disabled").touch()
    check(otter.wait(20) == 0, "native disabled check")
    api("hook-bridge/stop", {})
    log = (root / "native.log").read_text(encoding="utf-8")
    check("1 passed;" in log and (not args.model or "translation_joint_recovered_same_ocr=true" in log), "native gate")
    check(log.splitlines().count("ocr_review_without_copy=true") == 1, "missing or repeated OCR review proof")
    print("signed catalog, unapproved denial, OCR with and without copy, disabled commands: passed; local recovery:",
          bool(args.model))
    for line in log.splitlines():
        if "ocr_" in line and "_ms=" in line:
            print(line)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("loom", "native", "fixtures", "artifacts", "model"):
        parser.add_argument("--" + option, type=lambda s: Path(s).resolve(strict=True), required=option != "model")
    args = parser.parse_args()
    scratch = Path(tempfile.gettempdir()).resolve()
    check(all(p.drive.upper() == "C:" for p in (scratch, *filter(None, vars(args).values()))), "local C: inputs only")
    check(args.artifacts.is_relative_to(scratch), "use a disposable package/key directory in TEMP")
    if args.model:
        with args.model.open("rb") as stream:
            check(hashlib.file_digest(stream, "sha256").hexdigest() ==
                  "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e", "model mismatch")
    with tempfile.TemporaryDirectory(prefix="first-recognition-") as directory, ExitStack() as stack:
        run(args, Path(directory), stack)
