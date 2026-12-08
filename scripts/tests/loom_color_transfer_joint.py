"""Run an isolated Otter image Art gate (hidden unless foreground is requested)."""
import argparse
import base64
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import random
import secrets
import sqlite3
import struct
import subprocess
import time
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener, ProxyHandler
import tempfile
import zipfile
import zlib

import loom_background_provider

ART = "custom-1770131241684"
EXACT = ("desktop::application::execution_start::tests::shader::color_transfer::"
         "installed_loom_color_transfer_commits_native_png")
SCRATCH = Path("C:/Users/Public/nas_home/AI/GameEditor/linshi")
FILES = ("manifest.json", "art.runtime.json", "runtime/main.py", "runtime/shader_payload.py",
         "runtime/color_transfer.hlsl", "runtime/color_transfer.vert", "runtime/color_transfer.frag")
COMPARE_ID = "image-ab-compare"
COMPARE_TEST = ("desktop::application::execution_start::tests::image_compare::"
                "installed_loom_image_compare_binds_native_wipe")
COMPRESS_ID = "custom-1770146354922"
COMPRESS_TEST = ("desktop::application::execution_start::tests::image_compression::"
                 "installed_loom_compression_saves_original_png_and_jpeg")
CUTOUT_ID = "custom-remove-bg-cloud"
CUTOUT_TEST = ("desktop::application::execution_start::tests::background_removal::"
               "installed_loom_background_removal_commits_transparent_png")
PS_FILES = ("manifest.json", "art.runtime.json", "runtime/main.ps1")
CASES = {
    "color-transfer": (ART, EXACT, "OTTER_COLOR_TRANSFER_INPUT", FILES, 1),
    "color-transfer-full": (ART, EXACT, "OTTER_COLOR_TRANSFER_INPUT", FILES, 1),
    "ab-compare": (COMPARE_ID, COMPARE_TEST, "OTTER_IMAGE_COMPARE_INPUT", PS_FILES, 1),
    "ab-compare-foreground": (COMPARE_ID, COMPARE_TEST, "OTTER_IMAGE_COMPARE_INPUT", PS_FILES, 1),
    "compression": (COMPRESS_ID, COMPRESS_TEST, "OTTER_COMPRESSION_INPUT",
                    PS_FILES + ("runtime/compression.ps1",), 2),
    "background-removal": (CUTOUT_ID, CUTOUT_TEST, "OTTER_BACKGROUND_REMOVAL_ROOT",
                           loom_background_provider.PACKAGE_FILES, 2),
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def write_png(path, width, height, rows):
    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data
                + struct.pack(">I", zlib.crc32(tag + data)))

    assert len(rows) == height and all(len(row) == width * 4 for row in rows)
    path.write_bytes(b"\x89PNG\r\n\x1a\n"
                     + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(b"".join(b"\x00" + row for row in rows)))
                     + chunk(b"IEND", b""))


def fixture_for(case, root, manifest, api, contents, receipt):
    image = root / "input.png"
    if case in ("ab-compare", "ab-compare-foreground"):
        reference = root / "reference.png"
        visible = case == "ab-compare-foreground"
        if visible:
            for path, rgb in ((image, [235, 52, 161]), (reference, [31, 209, 237])):
                write_png(path, 360, 236, [bytes(rgb + [255]) * 360] * 236)
        else:
            write_png(image, 1, 2, [bytes([255, 0, 0, 255]), bytes([0, 0, 255, 255])])
            write_png(reference, 2, 1, [bytes([0, 255, 0, 128, 0, 0, 0, 0])])
        return {"manifest": str(manifest), "input": str(image), "reference": str(reference),
                "foreground": visible}
    if case == "compression":
        rng = random.Random(9714)
        for name, alpha in (("png", 128), ("jpg", 255)):
            rows = []
            for _ in range(64):
                row = bytearray()
                for _ in range(64):
                    channels = [rng.randrange(256) for _ in range(3)]
                    if alpha == 128:
                        channels = [255 if v >= 128 else 0 for v in channels]
                    row.extend(channels + [alpha])
                rows.append(row)
            write_png(root / (name + "-input.png"), 64, 64, rows)
        return {"manifest": str(manifest)}
    write_png(image, 3, 1, [bytes([255, 128, 64, 128, 16, 255, 77, 0, 1, 2, 3, 255])])
    reference = root / "reference.png"
    write_png(reference, 3, 1, [bytes([30, 75, 240, 255] * 3)])
    strength = 100 if case == "color-transfer-full" else 0

    def png_url(file):
        return "data:image/png;base64," + base64.b64encode(file.read_bytes()).decode("ascii")

    params = {"output_mode": "shader", "shader_abi": "otter.hlsl.v1", "strength": strength}
    run = api("/v1/tools/" + ART + "/execute", {"arguments": {
        "inputs": {"input": png_url(image), "reference": png_url(reference)}, "params": params}})
    (root / "result.json").write_text(json.dumps(run), encoding="utf-8")
    assert run["status"] == "succeeded", run.get("error")
    output = run["result"]
    assert output["type"] == "shader" and output["abi"] == "otter.hlsl.v1"
    assert output["source"].strip() == contents["runtime/color_transfer.hlsl"].decode().strip()
    assert output["textures"]["lut"].startswith("data:image/png;base64,")
    receipt["httpHlslLutVerified"] = True
    receipt["strength"] = strength
    return {"manifest": str(manifest), "image": str(image), "reference": str(reference),
            "strength": strength}


def verify_compressed_files(root, api):
    verification = {}
    for extension, mime, lossless in (("png", "image/png", True), ("jpg", "image/jpeg", False)):
        graph = (root / f"{extension}-graph.png").read_bytes()
        data_url = "data:image/png;base64," + base64.b64encode(graph).decode("ascii")
        replay = api("/v1/tools/" + COMPRESS_ID + "/execute", {"arguments": {
            "inputs": {"input": data_url}, "params": {"lossless": lossless, "quality_num": 70}}})
        assert replay["status"] == "succeeded", replay.get("error")
        output = replay["result"]
        entry = output["content"][0]
        assert entry["mimeType"] == mime
        prefix = f"data:{mime};base64,"
        assert entry["data"].startswith(prefix)
        expected = base64.b64decode(entry["data"][len(prefix):], validate=True)
        saved = (root / f"actual.{extension}").read_bytes()
        assert saved == expected, f"Otter changed the compressed {extension} bytes"
        assert len(graph) == output["originalBytes"]
        assert len(saved) == output["outputBytes"] <= len(graph)
        assert output["bytesSaved"] == len(graph) - len(saved)
        if not lossless:
            assert output["compression"] == "jpeg" and output["bytesSaved"] > 0
        verification[extension] = {
            "sha256": sha(saved), "inputBytes": len(graph), "outputBytes": len(saved),
            "method": output["compression"],
        }
    return verification


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    if not __debug__:
        parser.error("Run this integration gate without Python assertion optimization")
    parser.add_argument("--case", choices=CASES, default="color-transfer")
    for arg in ("daemon", "framework", "art", "test_trust", "otter_test_exe"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    for name, path in vars(args).items():
        if not isinstance(path, Path):
            continue
        resolved = path.resolve(strict=True)
        if resolved.drive.upper() != "C:":
            parser.error(f"{name} must resolve to the local C: drive")
        setattr(args, name, resolved)
    scratch = SCRATCH.resolve(strict=True)
    if scratch != SCRATCH or not scratch.is_dir():
        parser.error("Test scratch must be the configured local linshi directory")
    trust = json.loads(args.test_trust.read_text(encoding="utf-8"))
    publishers = trust.get("publishers", [])
    if (len(publishers) != 1 or publishers[0].get("publisherId") != "neuro.official"
            or publishers[0].get("revoked") is not False
            or not publishers[0].get("keyId", "").startswith("trial-only-")
            or not isinstance(publishers[0].get("publicKey"), str)):
        parser.error("Use an explicit trial-only publisher's public trust store")
    art_id, test, fixture_env, files, count = CASES[args.case]
    root = Path(tempfile.mkdtemp(prefix=f"otter-{args.case}-", dir=scratch))
    manifest = root / "discovery/loom.json"
    token = secrets.token_hex(32)
    print(root, flush=True)
    for name in ("tmp", "discovery", "configuration", "control"):
        (root / name).mkdir()
    background = args.case == "background-removal"
    # Only the temporary provider-rewritten Art is unsigned. No real profile is opened.
    policy = "allow_unsigned" if background else "require_trusted"
    trust = {"schemaVersion": 1, "publishers": [publishers[0]], "policy": policy}
    (root / "control/plugin-trust.json").write_text(json.dumps(trust), encoding="utf-8")
    with zipfile.ZipFile(args.art) as archive:
        contents = {name: archive.read(name) for name in files}
    assert json.loads(contents["manifest.json"])["id"] == art_id
    art = args.art.read_bytes()
    framework = args.framework.read_bytes()
    receipt = {"case": args.case, "artSha256": sha(art), "frameworkSha256": sha(framework),
               "files": {name: sha(data) for name, data in contents.items()}}
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(
        ("LOOM_", "OTTER_", "NEURO_"))}
    env.update(TEMP=str(root / "tmp"), TMP=str(root / "tmp"),
               LOOM_DAEMON_HOST="127.0.0.1", LOOM_DAEMON_PORT="0", LOOM_DAEMON_TOKEN=token,
               LOOM_CONTROL_PLANE_ROOT=str(root / "control"),
               LOOM_CONFIGURATION_ROOT=str(root / "configuration"),
               LOOM_RUN_STORE_PATH=str(root / "runs.sqlite3"),
               LOOM_CAPABILITY_MANIFEST_DIR=str(manifest.parent))
    with args.daemon.open("rb") as exe:
        receipt["daemonSha256"] = hashlib.file_digest(exe, "sha256").hexdigest()
    with args.otter_test_exe.open("rb") as exe:
        receipt["otterSha256"] = hashlib.file_digest(exe, "sha256").hexdigest()
    child = None
    bridge = False
    try:
        with (root / "daemon.log").open("wb") as log, ExitStack() as cleanup:
            child = subprocess.Popen([args.daemon], cwd=root, env=env, stdout=log, stderr=log)
            deadline = time.monotonic() + 20
            while not manifest.is_file():
                assert child.poll() is None and time.monotonic() < deadline
                time.sleep(.05)
            doc = json.loads(manifest.read_text(encoding="utf-8"))
            url = doc["transport"]["baseUrl"]
            parsed = urlsplit(url)
            assert child.pid == doc["pid"]
            assert parsed.scheme == "http" and parsed.hostname == "127.0.0.1" and parsed.port
            assert not (parsed.username or parsed.password or parsed.path or parsed.query or parsed.fragment)
            opener = build_opener(ProxyHandler({}), NoRedirect())

            def api(path, request, method="POST"):
                req = Request(url + path, json.dumps(request).encode(), {
                    "Authorization": "Bearer " + token, "Content-Type": "application/json"
                }, method=method)
                try:
                    with opener.open(req, timeout=40) as reply:
                        return json.load(reply)
                except HTTPError as error:
                    raise RuntimeError(f"{path}: {error.code}: {error.read(4096)!r}") from None

            receipt["framework"] = api("/v1/frameworks/install", {
                "zipBase64": base64.b64encode(framework).decode("ascii")})
            provider = None
            if background:
                colors = [12, 144, 72, 255, 24, 132, 71, 255, 202, 44, 80, 255]
                write_png(root / "input.png", 3, 1, [bytes(colors)])
                colors[3], colors[7] = 0, 117
                write_png(root / "cutout.png", 3, 1, [bytes(colors)])
                origin, provider = cleanup.enter_context(loom_background_provider.serve(root))
                art = loom_background_provider.for_loopback(art, origin)
                receipt["loopbackFixtureSha256"] = sha(art)
            receipt["art"] = api("/v1/arts/install", {
                "zipBase64": base64.b64encode(art).decode("ascii")})
            if background:
                assert receipt["framework"]["framework"]["trustStatus"] == "trusted"
                assert receipt["art"]["report"]["trustStatus"] == "unsigned"
                settings = api(f"/v1/arts/{CUTOUT_ID}/settings", {
                    "autoUpdate": False, "secretValues": {
                        "photoroom_api_key": loom_background_provider.FIXTURE_KEY,
                    },
                }, "PUT")
                binding = settings["credentialBindings"]["photoroom_api_key"]
                assert isinstance(binding, str) and binding.startswith("loom-art-secret-")
                assert loom_background_provider.FIXTURE_KEY not in json.dumps(settings)
                receipt["artCredentialBound"] = True
            else:
                data = fixture_for(args.case, root, manifest, api, contents, receipt)
            bridge = api("/v1/hook-bridge/start", {"port": 0})["running"]
            assert bridge
            assert json.loads(manifest.read_text(encoding="utf-8"))["hookBridge"]
            test_env = dict(env, OTTER_NATIVE_PROFILE_DIR=str(root / "otter-profile"))
            if background:
                test_env[fixture_env] = str(root)
            else:
                fixture = root / "otter-input.json"
                fixture.write_text(json.dumps(data), encoding="utf-8")
                test_env[fixture_env] = str(fixture)
            foreground = args.case == "ab-compare-foreground"
            if foreground:
                print("Click the magenta test pin to activate it, then right-click. "
                      "Select Compare A/B result, drag and release left, then right.", flush=True)
            with (root / "otter.log").open("wb") as test_log:
                run = subprocess.run([args.otter_test_exe, "--exact", test, "--ignored",
                                      "--nocapture"], cwd=root, env=test_env,
                                     stdout=test_log, stderr=test_log, timeout=145 if foreground else 40)
            receipt["otterExitCode"] = run.returncode
            db = sqlite3.connect((root / "runs.sqlite3").as_uri() + "?mode=ro", uri=True)
            try:
                runs = [json.loads(row[0]) for row in db.execute("SELECT run_json FROM runs")]
            finally:
                db.close()
            joint = [run for run in runs if run.get("surface") == "loom_hook_v1"]
            receipt["jointRuns"] = joint
            assert run.returncode == 0, f"Otter exited {run.returncode}; see {root / 'otter.log'}"
            output = (root / "otter.log").read_text(encoding="utf-8")
            assert "test result: ok. 1 passed;" in output
            assert len(joint) == count, joint
            assert all(row["toolId"] == "neuro.official/" + art_id for row in joint), joint
            statuses = sorted(row["status"] for row in joint)
            assert statuses == (["failed", "succeeded"] if background else ["succeeded"] * count), joint
            if background:
                assert provider.responses == [200, 403] and not provider.rejected_contract
                receipt["providerStatuses"] = provider.responses
                receipt["providerInputSha256"] = sha((root / "provider-input.png").read_bytes())
            if args.case == "compression":
                receipt["outputFiles"] = verify_compressed_files(root, api)
            if foreground:
                assert ("OTTER_IMAGE_COMPARE_FOREGROUND menu=selected left=released "
                        "right=released frames=reused" in output)
                receipt["foregroundWipeObserved"] = True
    finally:
        try:
            if bridge and child.poll() is None:
                receipt["bridgeStopped"] = api("/v1/hook-bridge/stop", {})["running"] is False
        finally:
            if child is not None:
                if child.poll() is None:
                    child.terminate()
                child.wait(timeout=10)
            manifest.unlink(missing_ok=True)
            (root / "receipt.json").write_text(json.dumps(receipt, indent=2), encoding="utf-8")
    assert receipt.get("bridgeStopped") is True, "owned bridge did not confirm shutdown"


if __name__ == "__main__":
    main()
