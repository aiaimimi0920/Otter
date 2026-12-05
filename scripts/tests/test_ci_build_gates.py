"""Protect the product check identity, tiered test selection, and packaging gates."""
from pathlib import Path
from unittest.mock import patch
import os
import re
import subprocess
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = (ROOT / ".github/workflows/build-otter-exe.yml").read_text(encoding="utf-8")
PUBLIC_WORKFLOW = (ROOT / ".github/workflows/public-portable.yml").read_text(encoding="utf-8")


def job(name, text=WORKFLOW):
    match = re.search(r"(?ms)^  " + re.escape(name) + r":\n(.*?)(?=^  [\w-]+:|\Z)", text)
    if not match:
        raise AssertionError(f"Missing job: {name}")
    return match[1]


def aggregate_bash(platform=os.name):
    # Use Bash from the same Git installation rather than resolving the WSL launcher.
    if platform == "nt":
        git_exec = subprocess.check_output(["git", "--exec-path"], text=True, encoding="utf-8").strip()
        return str(Path(git_exec).parents[2] / "bin" / "bash.exe")
    return "bash"


class BuildGateTests(unittest.TestCase):
    def test_windows_shell_never_resolves_the_wsl_launcher(self):
        with patch("subprocess.check_output", return_value="C:/Program Files/Git/mingw64/libexec/git-core"):
            self.assertEqual(aggregate_bash("nt"),
                             str(Path("C:/Program Files") / "Git" / "bin" / "bash.exe"))
        self.assertEqual(aggregate_bash("posix"), "bash")

    def test_stable_check_fails_closed_before_promotion(self):
        aggregate = job("build-windows-exe")
        self.assertIn("needs: [change-scope, build-windows-candidate]", aggregate)
        self.assertIn("if: ${{ always() }}", aggregate)
        self.assertIn('BUILD: ${{ needs.build-windows-candidate.result }}', aggregate)
        self.assertLess(aggregate.index('test "$BUILD" = success'), aggregate.index("Download same-run"))
        self.assertIn("name: otter-build-candidate", aggregate)
        self.assertIn("name: otter-portable-windows-x64", aggregate)
        self.assertEqual(aggregate.count("if:"), 3)
        self.assertEqual(aggregate.count("if: needs.change-scope.outputs.full == 'true'"), 2)
        self.assertIn('test "$SCOPE" = success', aggregate)
        self.assertIn('test "$FULL" = true', aggregate)
        self.assertIn("shell: bash", aggregate)
        for override in ("run-id:", "repository:", "github-token:"):
            self.assertNotIn(override, aggregate)
        self.assertNotIn("otter-portable-windows-x64", job("build-windows-candidate"))
        self.assertNotIn("continue-on-error", WORKFLOW)

    def test_docs_lane_is_offline_and_never_promotes_a_package(self):
        docs = job("change-scope")
        self.assertIn("python3 -m unittest discover", docs)
        self.assertIn("python3 scripts/ci_test_tier.py", docs)
        self.assertIn("if: steps.scope.outputs.full == 'false'", docs)
        self.assertIn("python3 scripts/check_changed_docs.py", docs)
        for command in ("npm ci", "node_modules", "cargo test", "cargo nextest", "upload-artifact"):
            self.assertNotIn(command, docs)
        self.assertNotIn("paths-ignore:", WORKFLOW)

    def test_aggregate_truth_table(self):
        # Execute the actual workflow shell, including fail-fast Actions behavior.
        aggregate = job("build-windows-exe")
        script = aggregate.split("        run: |\n", 1)[1].split("      - name:", 1)[0]
        script = "\n".join(line[10:] for line in script.splitlines())
        cases = []
        for scope in ("success", "failure", "cancelled", ""):
            for full in ("true", "false", ""):
                for build in ("success", "failure", "cancelled", "skipped", ""):
                    success = scope == "success" and ((full == "true" and build == "success") or
                                                       (full == "false" and build == "skipped"))
                    cases.append((scope, full, build, success))
        with tempfile.TemporaryDirectory() as directory:
            for scope, full, build, success in cases:
                env = dict(os.environ, SCOPE=scope, FULL=full, BUILD=build,
                           GITHUB_STEP_SUMMARY=(Path(directory) / "summary").as_posix())
                result = subprocess.run([aggregate_bash(), "-e", "-c", script], env=env)
                self.assertEqual(result.returncode == 0, success, (scope, full, build))

    def test_tiered_gates_and_release_cache_preserve_verification(self):
        candidate = job("build-windows-candidate")
        for required in (
            "assert-release-version.ps1",
            "cargo fetch --locked",
            "cargo fmt --all --check",
            "Run slim native tests with the locked graph",
            "Run full native tests with the locked graph",
            "cargo test --doc --locked --offline --workspace",
            "build-native-candidate.ps1",
            "package-native-candidate.ps1",
            "verify-native-package.ps1",
            "native-package-runtime.py",
            "test_native_package_runtime.py",
            "--mode strict",
            "native -> ../../otter-ci-release-target",
            "Split-Path -Parent $env:GITHUB_WORKSPACE",
        ):
            self.assertIn(required, candidate)
        self.assertNotIn("cache-hit", candidate)
        self.assertNotIn("npm ci", candidate)
        # Filter expressions must flow via environment variables rather than raw expression interpolation in shell code.
        self.assertIn("OTTER_NEXTEST_FILTER: ${{ needs.change-scope.outputs.nextest_filter }}", candidate)
        run_blocks = [step.split("run: |\n", 1)[1] for step in candidate.split("      - name:") if "run: |\n" in step]
        self.assertGreaterEqual(len(run_blocks), 5)
        for block in run_blocks:
            self.assertNotIn("${{ needs.change-scope.outputs.nextest_filter }}", block)
        # Public portable workflow enforces 5-release milestone full runs and never overrides release LTO.
        self.assertIn('scripts/ci_test_tier.py --check-tag "$GITHUB_REF_NAME"', job("source", PUBLIC_WORKFLOW))
        self.assertIn("cache-targets: false", job("portable", PUBLIC_WORKFLOW))
        self.assertNotIn("cache-directories:", PUBLIC_WORKFLOW + WORKFLOW)
        self.assertIn('case "$PRODUCT:$TIER" in false:skip|true:slim|true:full)', job("change-scope"))
        self.assertIn("Run full native tests with the locked graph", job("source", PUBLIC_WORKFLOW))
        self.assertIn("Run slim native tests with the locked graph", job("source", PUBLIC_WORKFLOW))
        self.assertNotIn("CARGO_PROFILE_", job("portable", PUBLIC_WORKFLOW))

    def test_standard_user_launcher_preserves_token_boundary_and_tier_forwarding(self):
        launcher = (ROOT / "scripts/ci-windows-standard-tests.ps1").read_text(encoding="utf-8")
        for required in (
            "cargo nextest list --locked --offline --workspace",
            "'--binaries-metadata'",
            "'--profile', [string]$context.profile",
            "if ($context.filter)",
            "if ($admin -or $env:USERNAME -ne 'OtterTestUser') { throw",
            "$standardExit -notin 0, 100",
            "test(art_prepare)",
            "if ($standardExit) { exit $standardExit }",
            "--no-fail-fast",
            '"($FilterExpr) & ($ordinary)"',
            '"($FilterExpr) - ($ordinary)"',
            '"not ($ordinary)"',
        ):
            self.assertIn(required, launcher)

    def test_only_capture_uia_worker_callers_move_to_the_standard_account(self):
        launcher = (ROOT / "scripts/ci-windows-standard-tests.ps1").read_text(encoding="utf-8")
        callers = re.search(r"(?ms)^\$captureUiaWorkers = @\(\n(.*?)^\) -join ' \| '$", launcher)
        self.assertIsNotNone(callers, "missing exact capture UIA worker filter")
        expected = (
            "desktop::capture_region::release::element::provider_tests::owned_list_rows_refine_the_quick_selector_and_crop_current_row",
            "capture_uia_probe::tests::owned_offscreen_control_returns_geometry_not_content",
            "capture_uia_probe::tests::stalled_geometry_child_times_out_and_releases_job_capacity",
        )
        self.assertCountEqual([row.strip() for row in callers[1].splitlines()],
                              [f"'test(={name})'" for name in expected])
        self.assertRegex(launcher, r'(?m)^\$ordinary = ".*\| \$captureUiaWorkers\) - test\(foreground_guard\)"$')

    def test_preflight_does_not_replace_or_relax_normal_gates(self):
        candidate = job("build-windows-candidate")
        warmup = candidate.index("Retest previous failed native cases")
        slim = candidate.index("Run slim native tests")
        full = candidate.index("Run full native tests")
        package = candidate.index("Build and verify the native Windows internal package")
        self.assertLess(warmup, slim)
        self.assertLess(slim, full)
        self.assertLess(full, package)
        self.assertIn("--no-tests=warn", candidate[warmup:slim])
        self.assertNotIn("--no-tests=warn", candidate[slim:])
        self.assertNotIn("PRIOR_FAILURES", candidate[slim:])
        self.assertIn("steps.full.outcome == 'failure'", candidate[full:package])
        self.assertNotIn("--fail-fast", candidate)

    def test_nextest_profiles_parallelize_pure_tests_and_serialize_win32_handles(self):
        config = tomllib.loads((ROOT / "native/.config/nextest.toml").read_text(encoding="utf-8"))
        self.assertEqual(config["test-groups"]["win32-serial"]["max-threads"], 1)
        for profile_name, min_threads in (("default", 6), ("ci", 4)):
            profile = config["profile"][profile_name]
            self.assertFalse(profile["fail-fast"])
            self.assertNotIn("default-filter", profile)
            self.assertGreaterEqual(profile["test-threads"], min_threads)
            priority = [entry for entry in profile["overrides"] if "priority" in entry]
            self.assertEqual(len(priority), 1)
            self.assertEqual(priority[0]["priority"], 100)
            serial = [entry for entry in profile["overrides"] if entry.get("test-group") == "win32-serial"]
            self.assertEqual(len(serial), 1)
            # Pure otter-native tests must not be blanket-forced into max-threads=1; desktop/Win32 suites must stay serialized.
            self.assertNotIn("package(otter-native)", serial[0]["filter"])
            for guarded in ("binary(integration)", "desktop::", "clipboard", "capture", "window", "focus", "uia"):
                self.assertIn(guarded, serial[0]["filter"])


if __name__ == "__main__":
    unittest.main()
