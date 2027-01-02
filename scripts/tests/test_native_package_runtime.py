"""Isolated regressions for package-probe decisions; simulated process results do not replace actual EXE runtime gates."""
from contextlib import nullcontext, redirect_stdout
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import tomllib
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
import zipfile

SPEC = importlib.util.spec_from_file_location(
    "native_package_runtime", Path(__file__).with_name("native-package-runtime.py"))
RUNTIME = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RUNTIME)
COMPARE_SPEC = importlib.util.spec_from_file_location(
    "ci_compare_runtime", Path(__file__).resolve().parents[1] / "ci_compare_runtime.py")
COMPARE = importlib.util.module_from_spec(COMPARE_SPEC)
COMPARE_SPEC.loader.exec_module(COMPARE)
HOOK_SPEC = importlib.util.spec_from_file_location(
    "live_hook_package", Path(__file__).with_name("live-hook-package.py"))
HOOK = importlib.util.module_from_spec(HOOK_SPEC)
HOOK_SPEC.loader.exec_module(HOOK)


class PackageRuntimeTests(unittest.TestCase):
    def test_live_matrix_stages_each_case_with_its_own_library_and_the_same_dll(self):
        cases = []

        def record(exe, layout, name, *, ignored=True):
            owner = exe.read_text(encoding="ascii")
            self.assertEqual(exe.parent.name, layout)
            dll = exe.parent / "otter_live_hover_hook.dll"
            expected = {"missing": None, "damaged": b"MZ truncated", "old": b"old", "matched": b"current"}
            self.assertEqual(dll.read_bytes() if dll.exists() else None, expected[layout])
            self.assertEqual(ignored, owner == "runtime")
            cases.append((layout, owner, name.split("::")[0]))

        with tempfile.TemporaryDirectory() as directory, patch.object(HOOK, "run", record):
            def source(name):
                path = Path(directory) / name
                path.write_bytes(name.encode("ascii"))
                return str(path)

            args = ["live-hook-package.py", source("runtime"), source("current"), source("old"),
                    "--old-sha256", hashlib.sha256(b"old").hexdigest(), "--native-test", source("native")]
            with patch("sys.argv", args), patch("sys.stderr", io.StringIO()), self.assertRaises(SystemExit):
                HOOK.main()
            self.assertEqual(cases, [])
            with patch("sys.argv", args + ["--capture-test", source("capture"), "--relay-test", source("relay")]):
                HOOK.main()
        expected = [(layout, owner, module) for layout in ("missing", "damaged", "old", "matched")
                    for owner, module in (("runtime", "live_native_hooks"), ("capture", "capture_region"),
                                          ("capture", "capture_region"), ("native", "desktop"), ("relay", "live_relay_image"))]
        self.assertCountEqual(cases, expected + [("matched", "runtime", "live_recovery_client")])

    def test_release_profile_preserves_panic_recovery(self):
        manifest = Path(__file__).resolve().parents[2] / "native/Cargo.toml"
        with manifest.open("rb") as source:
            profile = tomllib.load(source)["profile"]["release"]
        self.assertEqual(profile.get("panic", "unwind"), "unwind")

    def run_probe(self, fault=None, aliased_root=False, public=False, direct=False):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            if aliased_root:
                # A real parent traversal reproduces path aliases without 8.3 names or symlink privileges.
                (root / "alias").mkdir()
                root = root / "alias" / ".."
            package = root / "package"
            package.mkdir()
            exe = b"isolated unit-test executable placeholder"
            dll = b"test DLL placeholder"
            digest = hashlib.sha256(exe).hexdigest()
            bundle = package / ("Otter-native-v1.2.3-windows-x64.zip" if public else "Otter-native-test-windows-x64-internal.zip")
            with zipfile.ZipFile(bundle, "w") as archive:
                archive.writestr("otter.exe", exe)
                archive.writestr("otter_live_hover_hook.dll", dll)
            (package / "archive-verification.json").write_text(
                json.dumps({"executableSha256": digest, "archive": bundle.name,
                            "archiveSha256": hashlib.sha256(bundle.read_bytes()).hexdigest()}), encoding="utf-8")
            payload = package / "payload"
            payload.mkdir()
            payload_files = {"otter.exe": exe, "otter_live_hover_hook.dll": dll}
            entries = []
            for name, content in payload_files.items():
                (payload / name).write_bytes(content)
                entries.append(dict(path=f"payload/{name}", sha256=hashlib.sha256(content).hexdigest()))
            (package / "provenance.json").write_text(json.dumps(dict(files=entries)), encoding="utf-8")
            evidence_arg = root / "evidence"
            evidence = evidence_arg.resolve()
            if aliased_root:
                self.assertNotEqual(evidence_arg, evidence)
            calls = []

            def run_job(command, work, env, out, err, timeout, **options):
                label = work.name
                calls.append(label)
                self.assertEqual(Path(command[0]), evidence / "unpacked/otter.exe")
                self.assertEqual((evidence / "unpacked/otter_live_hover_hook.dll").read_bytes(), dll)
                arguments = {
                    "workspace-check": ["--workspace-check"],
                    "pinned-session-check": ["--session", str(evidence / "pinned-session.json"),
                                             "--session-assets", str(evidence / "assets"),
                                             "--session-check"],
                    "smoke-disabled": ["--smoke-test"],
                    "pin-missing-image": ["--pin"],
                    "unknown-option": ["--unknown-option"],
                    "resident-startup": [],
                }
                self.assertEqual(command[1:], arguments[label])
                self.assertEqual(Path(env["OTTER_NATIVE_PROFILE_DIR"]), work / "profile")
                self.assertEqual(Path(env["TEMP"]), work / "temp")
                self.assertNotIn("OTTER_RUNTIME_TEST_SENTINEL", env)
                self.assertNotIn("LOOM_RUNTIME_TEST_SENTINEL", env)
                if label == "resident-startup":
                    self.assertEqual(timeout, 30)
                    self.assertEqual(options["desktop"], "private\\probe")
                    self.assertEqual(Path(env["APPDATA"]), work / "roaming")
                    self.assertEqual(Path(env["LOCALAPPDATA"]), work / "local")
                    self.assertTrue(json.loads(
                        (work / "profile/loom-autoconnect-paused.json").read_text(encoding="utf-8"))["paused"])
                    if fault == "resident-crash":
                        return {"status": "exited", "exitCode": 101}
                    observe = options["on_poll"]
                    self.assertTrue(observe(2468))  # No workspace yet.
                    self.assertTrue(observe(2468))  # First sighting.
                    self.assertTrue(observe(2468))  # Workspace obscured by a modal.
                    self.assertTrue(observe(2468))  # Stability restarts.
                    self.assertFalse(observe(2468))
                    return {"status": "cancelled", "exitCode": 1460}
                self.assertFalse(options)
                success = label in ("workspace-check", "pinned-session-check")
                self.assertEqual(timeout, 60 if success else 15)
                markers = {
                    "workspace-check": (
                        "native-workspace-startup: loaded=false readonly=false manual-target=false\n"
                        "native-session-check: windows=1\n"
                        "native-session-render-check: paints=2 device-recreated=true"),
                    "pinned-session-check": (
                        "native-session-check: windows=1\n"
                        "native-session-render-check: paints=2 device-recreated=true"),
                    "smoke-disabled": "--smoke-test is disabled in release builds",
                    "pin-missing-image": "requires an image",
                    "unknown-option": "Usage:",
                }
                if fault == "missing-marker" and label == "workspace-check":
                    markers[label] = "native-workspace-startup: loaded=false"
                (out if success else err).write(markers[label].encode("utf-8"))
                if fault == "workspace-write" and label == "workspace-check":
                    (work / "profile/workspace.json").write_bytes(b"unexpected")
                if fault == "fixture-residue" and label == "workspace-check":
                    (work / "temp/otter-session-fixture-unreleased").mkdir()
                if fault == "image-write" and label == "pinned-session-check":
                    (evidence / "assets/pinned-fixture.png").write_bytes(b"unexpected")
                if fault == "session-write" and label == "pinned-session-check":
                    (evidence / "pinned-session.json").write_bytes(b"unexpected")
                code = 0 if success else 1
                if fault == "wrong-exit" and label == "smoke-disabled":
                    code = 0
                return {"status": "timeout" if fault == "non-exited" else "exited", "exitCode": code}

            job = SimpleNamespace(run_job=run_job)
            win = SimpleNamespace(
                private_desktop=lambda: nullcontext((1, {"station": "private", "desktop": "probe"})),
                root_classes=Mock(side_effect=[
                    [], ["Otter.Native.Workspace"], ["Otter.Native.Workspace", "#32770"],
                    ["Otter.Native.Workspace"], ["Otter.Native.Workspace"],
                ]))
            argv = ["probe", "--candidate-dir" if direct else "--package-dir",
                    str(package), "--evidence-dir", str(evidence_arg)]
            if public:
                argv.append("--public-release")
            with patch("sys.argv", argv), redirect_stdout(io.StringIO()), \
                    patch.dict("os.environ", OTTER_RUNTIME_TEST_SENTINEL="1",
                               LOOM_RUNTIME_TEST_SENTINEL="1"), \
                    patch.object(RUNTIME, "load_module", side_effect=[job, win]), \
                    patch.object(RUNTIME, "monotonic", side_effect=[1.0, 3.0, 4.0]), \
                    patch.object(RUNTIME.subprocess, "run") as verify:
                if fault:
                    with self.assertRaises(RuntimeError):
                        RUNTIME.main()
                    self.assertFalse((evidence / "runtime.json").exists())
                    return
                RUNTIME.main()
                if direct:
                    self.assertEqual(verify.call_args.args[0][-3:], ["verify", str(package.resolve()), "internal"])
                    self.assertEqual(verify.call_args.kwargs, {"check": True})
                else:
                    verify.assert_not_called()
            receipt = json.loads((evidence / "runtime.json").read_text(encoding="utf-8"))
            self.assertEqual(receipt["executableSha256"], digest)
            self.assertEqual(receipt["hoverDllSha256"], hashlib.sha256(dll).hexdigest())
            self.assertEqual(receipt["inputKind"], "verified-candidate" if direct else "verified-archive")
            self.assertEqual(receipt["archiveSha256"], None if direct else RUNTIME.hash_file(bundle))
            self.assertFalse(receipt["visibleMenuTested"])
            self.assertEqual(calls, ["workspace-check", "pinned-session-check",
                                    "smoke-disabled", "pin-missing-image", "unknown-option",
                                    "resident-startup"])
            self.assertTrue(receipt["checks"][0]["workspaceUnwritten"])
            self.assertTrue(receipt["checks"][1]["sourceUnchanged"])
            self.assertTrue(receipt["residentStartup"]["workspaceReady"])
            return receipt

    def test_isolated_release_probes_accept_only_expected_results(self):
        self.run_probe()
        self.run_probe(public=True)
        self.run_probe(direct=True)

    def test_isolated_release_probes_resolve_input_path_aliases(self):
        self.run_probe(aliased_root=True)

    def test_same_payload_comparison_rejects_missing_or_weakened_coverage(self):
        direct = self.run_probe(direct=True)
        archive = self.run_probe()
        COMPARE.compare(direct, archive)
        for key in ("executableSha256", "hoverDllSha256"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                COMPARE.compare(direct, {**archive, key: "0" * 64})
        for resident in ({}, {**archive["residentStartup"], "workspaceReady": False}):
            with self.assertRaisesRegex(ValueError, "Unverified startup probe: resident-startup"):
                COMPARE.compare(direct, {**archive, "residentStartup": resident})
        for changed in (archive["checks"][:-1],
                        [{**archive["checks"][0], "timeoutSeconds": 59}, *archive["checks"][1:]]):
            with self.assertRaises(ValueError):
                COMPARE.compare(direct, {**archive, "checks": changed})
        for key in ("executableSha256", "hoverDllSha256"):
            with self.subTest(equal_invalid_digest=key), self.assertRaises(ValueError):
                COMPARE.compare({**direct, key: "not-a-digest"}, {**archive, key: "not-a-digest"})
        label = "pinned-session-check"
        corrupt = [{**row, "sourceUnchanged": False} if row["label"] == label else row
                   for row in direct["checks"]]
        with self.assertRaisesRegex(ValueError, f"Unverified startup probe: {label}"):
            COMPARE.compare({**direct, "checks": corrupt}, {**archive, "checks": corrupt})
        with self.assertRaises(ValueError):
            COMPARE.compare(archive, direct)

    def test_failed_checks_never_produce_a_success_receipt(self):
        for fault in ("missing-marker", "workspace-write", "image-write", "session-write",
                      "wrong-exit", "fixture-residue", "non-exited", "resident-crash"):
            with self.subTest(fault=fault):
                self.run_probe(fault)


if __name__ == "__main__":
    unittest.main()
