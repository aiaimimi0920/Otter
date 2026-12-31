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
CANDIDATE_WORKFLOW = (ROOT / ".github/workflows/windows-candidate.yml").read_text(encoding="utf-8")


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
    def test_codeql_init_and_analyze_share_one_pinned_revision(self):
        workflow = (ROOT / ".github/workflows/codeql.yml").read_text(encoding="utf-8")
        # Analyze reads version-specific configuration written by init.
        steps = re.findall(
            r"(?m)^[ \t]*(?:- )?uses: github/codeql-action/(init|analyze)@(\S+)",
            job("analyze", workflow),
        )
        self.assertEqual([name for name, _ in steps], ["init", "analyze"])
        self.assertRegex(steps[0][1], r"^[0-9a-f]{40}$")
        self.assertEqual(steps[0][1], steps[1][1])

    def test_windows_shell_never_resolves_the_wsl_launcher(self):
        with patch("subprocess.check_output", return_value="C:/Program Files/Git/mingw64/libexec/git-core"):
            self.assertEqual(aggregate_bash("nt"),
                             str(Path("C:/Program Files") / "Git" / "bin" / "bash.exe"))
        self.assertEqual(aggregate_bash("posix"), "bash")

    def test_stable_check_requires_windows_gates_without_delivering_a_zip(self):
        aggregate = job("build-windows-exe")
        self.assertIn("needs: [change-scope, native-tests, windows-release]", aggregate)
        self.assertIn("if: ${{ always() }}", aggregate)
        self.assertIn('TESTS: ${{ needs.native-tests.result }}', aggregate)
        self.assertIn('RELEASE: ${{ needs.windows-release.result }}', aggregate)
        self.assertLess(aggregate.index("Verify every planned test passed once"),
                        aggregate.index("Product tests and Release startup passed"))
        self.assertIn('test "$SCOPE" = success', aggregate)
        self.assertIn('test "$FULL" = true', aggregate)
        self.assertIn("shell: bash", aggregate)
        for forbidden in ("*.zip", "otter-portable-windows-x64"):
            self.assertNotIn(forbidden, WORKFLOW)
        self.assertNotIn("continue-on-error", WORKFLOW)

    def test_manual_candidate_rebuilds_verifies_and_uploads_after_exact_main_evidence(self):
        self.assertIn("  workflow_dispatch:", CANDIDATE_WORKFLOW)
        self.assertNotIn("  push:", CANDIDATE_WORKFLOW)
        source = job("source", CANDIDATE_WORKFLOW)
        for required in ('test "$GITHUB_REF" = refs/heads/main', 'test "$EXPECTED_SHA" = "$GITHUB_SHA"',
                         "ci_verified_product.py"):
            self.assertIn(required, source)
        candidate = job("candidate", CANDIDATE_WORKFLOW)
        for required in ("needs: source", "ci-windows-internal-package.ps1 -CompareRuntime",
                         "*-internal.zip", "archive-verification.json", "otter-runtime/runtime.json",
                         "otter-runtime-direct/runtime.json", "otter-portable-windows-x64"):
            self.assertIn(required, candidate)
        self.assertLess(candidate.index("-CompareRuntime"), candidate.index("actions/upload-artifact"))

    def test_scoped_defender_is_opt_in_internal_candidate_only(self):
        source = job("source", CANDIDATE_WORKFLOW)
        candidate = job("candidate", CANDIDATE_WORKFLOW)
        self.assertRegex(CANDIDATE_WORKFLOW, r"scoped_defender:\n(?:        .*\n)*        default: false\n")
        self.assertIn('if [ "$SCOPED_DEFENDER" = true ]; then test "$EXPECTED_SHA" = "$GITHUB_SHA"; fi', source)
        self.assertIn("runs-on: windows-latest", candidate)
        self.assertIn("OTTER_CANDIDATE_RUNNER_ENVIRONMENT: ${{ runner.environment }}", candidate)
        self.assertIn("save-if: ${{ !inputs.scoped_defender }}", candidate)
        self.assertIn("Test-OtterCandidateDefenderScope.ps1", candidate)
        self.assertNotIn("ScopedDefender", WORKFLOW + PUBLIC_WORKFLOW)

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
        for full, expected in (("true", "success"), ("false", "skipped")):
            baseline = dict(SCOPE="success", FULL=full, TESTS=expected, RELEASE=expected)
            cases.append((baseline, True))
            for field, variants in (
                ("SCOPE", ("failure", "cancelled", "skipped", "")),
                ("FULL", ("", "unexpected")),
                *((field, ("success", "failure", "cancelled", "skipped", ""))
                  for field in ("TESTS", "RELEASE")),
            ):
                for bad in variants:
                    if bad != baseline[field]:
                        cases.append((dict(baseline, **{field: bad}), False))
        with tempfile.TemporaryDirectory() as directory:
            for settings, success in cases:
                env = dict(os.environ, **settings,
                           GITHUB_STEP_SUMMARY=(Path(directory) / "summary").as_posix())
                result = subprocess.run([aggregate_bash(), "-e", "-c", script], env=env)
                self.assertEqual(result.returncode == 0, success, settings)

    def test_tiered_gates_and_release_cache_preserve_verification(self):
        release = job("windows-release")
        lanes = job("native-tests")
        for required in (
            "assert-release-version.ps1",
            "cargo fetch --locked",
            "cargo fmt --all --check",
            "Verify pinned third-party sources before test compilation",
            "cargo test --doc --locked --offline --workspace",
            "test_native_package_runtime.py",
            "--mode strict",
            "native -> ../../otter-ci-release-target",
        ):
            self.assertIn(required, lanes)
        for required in ("ci-windows-internal-package.ps1 -RuntimeOnly",
                         "Retain verified product startup evidence",
                         "otter-native-candidate/provenance.json"):
            self.assertIn(required, release)
        for required in ("shard: '1/2'", "shard: '2/2'", "account: Interactive",
                         "needs: change-scope", "-RetainTestReports",
                         "run_attempt", "fail-fast: false"):
            self.assertIn(required, lanes)
        self.assertIn("needs: change-scope", release)
        self.assertNotIn("cache-hit", lanes)
        self.assertNotIn("npm ci", lanes)
        self.assertIn("--standard-shards 2", job("build-windows-exe"))
        pipeline = (ROOT / "scripts/ci-windows-internal-package.ps1").read_text(encoding="utf-8")
        for required in ("build-native-candidate.ps1", "package-native-candidate.ps1", "verify-native-package.ps1",
                         "native-package-runtime.py", "--candidate-dir", "--package-dir", "ci_compare_runtime.py",
                         "Split-Path -Parent $env:GITHUB_WORKSPACE"):
            self.assertIn(required, pipeline)
        # Filter expressions must flow via environment variables rather than raw expression interpolation in shell code.
        self.assertIn("OTTER_NEXTEST_FILTER: ${{ needs.change-scope.outputs.nextest_filter }}", lanes)
        for step in lanes.split("      - name:"):
            if "        run:" in step:
                self.assertNotIn("${{ needs.change-scope.outputs.nextest_filter }}",
                                 step.split("        run:", 1)[1])
        # Public portable workflow enforces 5-release milestone full runs and never overrides release LTO.
        self.assertIn('scripts/ci_test_tier.py --check-tag "$GITHUB_REF_NAME"', job("source", PUBLIC_WORKFLOW))
        self.assertIn("cache-targets: false", job("portable", PUBLIC_WORKFLOW))
        self.assertNotIn("cache-directories:", PUBLIC_WORKFLOW + WORKFLOW)
        self.assertIn('case "$PRODUCT:$TIER" in false:skip|true:slim|true:full)', job("change-scope"))
        self.assertIn("ci_verified_product.py --full --require-candidate", job("source", PUBLIC_WORKFLOW))
        self.assertNotIn("--require-candidate", job("source", PUBLIC_WORKFLOW).split('test "$GITHUB_REF_TYPE" = tag', 1)[1])
        self.assertIn('flags+=(--full)', job("source", PUBLIC_WORKFLOW))
        self.assertIn("security-mode: enforce", job("dependency-security", PUBLIC_WORKFLOW))
        security = (ROOT / ".github/workflows/dependency-security.yml").read_text(encoding="utf-8")
        self.assertIn("github.event_name == 'workflow_dispatch' && 'enforce'", security)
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
            "return $standardExit",
            "--no-fail-fast",
            '"($Selection) & ($ordinary)"',
            '"($Selection) - ($ordinary)"',
            '"not ($ordinary)"',
        ):
            self.assertIn(required, launcher)

    def test_slim_host_line_tables_are_scoped_to_the_test_build(self):
        lanes = job("native-tests")
        launcher = (ROOT / "scripts/ci-windows-standard-tests.ps1").read_text(encoding="utf-8")
        switch = "if ($env:TIER -eq 'slim') { $options.SlimHostLineTables = $true }"
        override = "profile.test.package.otter-native.debug='line-tables-only'"
        self.assertIn(switch, lanes)
        self.assertEqual(WORKFLOW.count("SlimHostLineTables"), 1)
        self.assertIn("if ($SlimHostLineTables -and [string]::IsNullOrWhiteSpace($FilterExpr))", launcher)
        self.assertRegex(launcher, r"(?s)if \(\$PreflightOnly -and .*?\$RetainTestReports -or \$SlimHostLineTables")
        self.assertIn(f'''if ($SlimHostLineTables) {{
    $buildOptions = @('--config', "{override}")
}}''', launcher)
        self.assertEqual(launcher.count("$buildOptions"), 2)
        self.assertEqual(launcher.count("@buildOptions"), 1)
        self.assertIn("--list-type binaries-only --message-format json @buildOptions)", launcher)
        self.assertNotIn(override, WORKFLOW + PUBLIC_WORKFLOW)

    def test_release_validation_does_not_use_public_identity_or_attestation(self):
        source = job("source", PUBLIC_WORKFLOW)
        self.assertIn('test "$GITHUB_REF" = refs/heads/main', source)
        self.assertIn('test "$GITHUB_REF_TYPE" = tag', source)
        self.assertIn("git merge-base --is-ancestor", source)
        self.assertIn("security-mode: enforce", job("dependency-security", PUBLIC_WORKFLOW))
        portable = job("portable", PUBLIC_WORKFLOW)
        self.assertIn("-PublicRelease:(!$validate) -ReleaseValidation:$validate", portable)
        self.assertIn("otter-release-validation-", portable)
        receipts = job("verify-receipts", PUBLIC_WORKFLOW)
        self.assertIn('test "$(cat "$zip.sha256")" = "$hash  $zip"', receipts)
        self.assertIn("archive-verification.json", receipts)
        self.assertIn("../runtime/runtime.json", receipts)
        self.assertNotIn("attestations: write", receipts)
        self.assertIn("if: github.ref_type == 'tag' && !inputs.validation_only",
                      job("attest", PUBLIC_WORKFLOW))
        self.assertNotIn("contents: write", PUBLIC_WORKFLOW)

    def test_assetlibrary_handoff_requires_attested_public_tag_without_credentials(self):
        portable = job("portable", PUBLIC_WORKFLOW)
        handoff = job("assetlibrary-handoff", PUBLIC_WORKFLOW)
        guard = ("github.repository == 'aiaimimi0920/Otter' && github.ref_type == 'tag' && "
                 "!inputs.validation_only && vars.ASSETLIBRARY_HANDOFF == 'true'")
        self.assertIn(guard, portable)
        self.assertIn(guard, handoff)
        self.assertLess(portable.index("native-package-runtime.py"), portable.index("id: assetlibrary-manifest"))
        self.assertEqual(portable.count("actions/upload-artifact@"), 1)
        self.assertIn("package/payload/package-manifest.json", portable)
        for required in ("needs: [portable, attest]", "permissions: {}", "steps.bind.outputs.binding",
                         "needs.portable.outputs.signing_manifest", "needs.portable.outputs.signing_attempt",
                         "ARTIFACT: ${{ needs.portable.outputs.artifact }}", "GITHUB_STEP_SUMMARY",
                         "al1:otter:$GITHUB_REF_NAME:$GITHUB_SHA:$GITHUB_RUN_ID:$ATTEMPT:$ARTIFACT:$MANIFEST"):
            self.assertIn(required, handoff)
        self.assertNotRegex(handoff, r"uses:|secrets\.|: write|continue-on-error|always\(")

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
        lanes = job("native-tests")
        self.assertIn("$options.PreviousFailures = $env:PRIOR_FAILURES", lanes)
        self.assertIn("matrix.lane == 'interactive' && needs.change-scope.outputs.previous_failures", lanes)
        self.assertNotIn("cargo nextest run", lanes)
        self.assertIn("needs.change-scope.outputs.test_tier == 'full'", lanes)
        self.assertNotIn("--fail-fast", lanes)
        launcher = (ROOT / "scripts/ci-windows-standard-tests.ps1").read_text(encoding="utf-8")
        self.assertEqual(launcher.count("cargo nextest list"), 1)
        self.assertEqual(launcher.count("New-LocalUser"), 1)
        self.assertIn("if ($Preflight) { '--no-tests=warn' } else { '--no-tests=fail' }", launcher)
        self.assertIn("if ($PreviousFailures -or $AccountPartition -ne 'Interactive')", launcher)
        self.assertIn("if ($Preflight -or $AccountPartition -ne 'Interactive')", launcher)
        self.assertLess(launcher.index("if ($retest -or $PreflightOnly) { exit $retest }"),
                        launcher.index("exit (Invoke-NextestPartitions $FilterExpr $false)"))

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
        for profile in config["profile"].values():
            groups = [row for row in profile["overrides"] if row.get("test-group") == "win32-serial"]
            self.assertEqual(len(groups), 1)
            for scope in ("native_protocol::tests::layer_transfer",
                          "device_session_client::tests::live_control::source_runtime::reconnect"):
                self.assertIn(f"test(/^{scope}::/)", groups[0]["filter"])
            nested_topmost = ("native_protocol::tests::nested::"
                              "nested_completion_keeps_parent_menu_topmost_until_parent_returns")
            self.assertIn(f"test(={nested_topmost})", groups[0]["filter"])


if __name__ == "__main__":
    unittest.main()
