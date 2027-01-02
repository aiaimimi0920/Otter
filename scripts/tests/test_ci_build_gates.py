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
            "capture_region::release::element::provider_tests::owned_list_rows_refine_the_quick_selector_and_crop_current_row",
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
        for profile_name, min_threads in (("default", 6), ("ci", 4), ("headless", 6)):
            profile = config["profile"][profile_name]
            self.assertFalse(profile["fail-fast"])
            if profile_name != "headless":
                self.assertNotIn("default-filter", profile)
            self.assertGreaterEqual(profile["test-threads"], min_threads)
            # Nextest checks profile-specific overrides before inherited default settings.
            if profile_name != "default":
                self.assertFalse(any("test-group" in row or "priority" in row
                                     for row in profile.get("overrides", [])))
        overrides = config["profile"]["default"]["overrides"]
        priority = [row for row in overrides if "priority" in row]
        self.assertEqual([row["priority"] for row in priority], [100])
        self.assertIn("uia_select_system_relocation_preserves_selection_expand_and_change_queue", priority[0]["filter"])
        self.assertIn("javascript_foreground_guard_restores_owned_foreground_on_unwind", priority[0]["filter"])
        groups = [row for row in overrides if "test-group" in row]
        self.assertEqual([row["test-group"] for row in groups],
                         ["@global", "@global", "@global", "private-auth",
                          "@global", "private-auth", "@global", "private-auth",
                          "win32-serial", "private-auth", "private-auth", "private-auth", "win32-serial"])
        self.assertEqual(config["test-groups"]["private-auth"]["max-threads"], 3)
        serial = groups[-1]["filter"]
        self.assertNotIn("package(otter-native)", serial)
        for package in ("desktop-kit", "render-surface", "preferences-ui", "surface-ui", "relay-ui",
                        "capture-ui", "record-ui"):
            self.assertIn(f"package(otter-{package})", serial)
        for guarded in ("binary(integration)", "desktop::", "clipboard", "capture", "window", "focus", "uia",
                        "foreground", "surface_javascript", "stale_pool_size_delivers_full_static_frame"):
            self.assertIn(guarded, serial)
        for scope in ("native_protocol::tests::layer_transfer",
                      "device_session_client::tests::live_control::source_runtime::reconnect"):
            self.assertIn(f"test(/^{scope}::/)", serial)
        nested_topmost = ("native_protocol::tests::nested::"
                          "nested_completion_keeps_parent_menu_topmost_until_parent_returns")
        self.assertIn(f"test(={nested_topmost})", serial)

    def test_parallel_exceptions_are_binary_scoped_and_exclude_real_desktop_siblings(self):
        config = tomllib.loads((ROOT / "native/.config/nextest.toml").read_text(encoding="utf-8"))
        groups = [row["filter"].strip() for row in config["profile"]["default"]["overrides"]
                  if "test-group" in row]
        # Keep each exception a positive, anchored binary/module pair, not a name substring.
        expected = {
            "otter-core": ("long_capture", "capture_selection", "capture_boolean_region"),
            "otter-interaction": ("capture_delay_seconds", "export_panel"),
            "otter-media": ("native_menu_layout", "capture_color"),
            "otter-session-store": ("capture_history", "clipboard_cache", "clipboard_history"),
            "otter-surface-engine": ("surface_javascript_wire",),
            "otter-desktop-kit": ("clipboard_dib",),
            "otter-native": ("desktop::export",),
        }
        rows = re.split(r"\s+\|\s+", groups[0])
        self.assertEqual(len(rows), len(expected))
        for row in rows:
            match = re.fullmatch(r"\(binary_id\(=([\w-]+)\) & test\(/\^\(([:\w|]+)\)::/\)\)", row)
            self.assertIsNotNone(match, row)
            self.assertCountEqual(match[2].split("|"), expected.pop(match[1]))
        worker = re.fullmatch(
            r"binary_id\(=otter-surface-engine\) & \(\s*"
            r"test\(=surface_javascript_worker::tests::javascript_private_mode_is_exclusive\)\s*"
            r"\| \(test\(/\^surface_javascript_worker::engine::/\) & !test\(/(.+?)/\)\)\s*\)", groups[1])
        self.assertIsNotNone(worker)
        for name in ("javascript_css_projection_profile_phase_attribution",
                     "javascript_css_hover_engine_256_nodes_16_rules_use_original_budget",
                     "javascript_nth_child_engine_multiple_rules_use_original_operation_budget",
                     "javascript_service_engine_mounts_stock_monitor_package_with_native_layout_and_raster"):
            self.assertRegex(name, worker[1])

        # Fixture allowlists must end at a direct test, not cover arbitrary nested suites.
        def fixture_patterns(binary, expression, count=2):
            test = r"test\(/(\^.+\$)/\)"
            alternatives = r"\s*\| ".join([test] * count)
            match = re.fullmatch(rf"binary_id\(={binary}\) & \(\s*{alternatives}\s*\)", expression)
            self.assertIsNotNone(match, expression)
            return re.compile("|".join(match.groups()))

        surface = fixture_patterns("otter-surface-ui", groups[2])
        edit = "surface_window::tests::edit_tests::"
        for prefix in ("tile_window::render::art::scroll::memory::tests", "tile_window::render::local_tests",
                       edit + "fonts", edit + "number::paste", edit + "number::erase"):
            self.assertRegex(prefix + "::example", surface)
        for prefix in ("tile_window::render::presented_tests", "tile_window::keyboard", "surface_window::uia",
                       "surface_window::switch_tests", edit + "navigation", edit + "number::filter",
                       edit + "number::spinner", edit + "fonts::unknown", "other::" + edit + "limits"):
            self.assertNotRegex(prefix + "::example", surface)

        auth = fixture_patterns("otter-native", groups[3])
        sender = "desktop::application::projection_sender::tests::"
        root = "desktop::application::authorization::tests::"
        inbox = root + "projection_inbox::"
        owner = inbox + "receive_owner::"
        for name in (root + "cancellation_preserves_stop_failure_by_state_not_translated_text",
                     root + "projection_policy::receive_policy_shared_native_menu_persists_and_survives_service_reset",
                     inbox + "projection_peer_read_timeout_does_not_prove_disconnect",
                     inbox + "guard::duplicate_refresh_does_not_clear_an_active_request_or_candidates",
                     owner + "projection_receive_owner_cannot_retarget_ready_to_equal_bytes_in_a_new_source",
                     owner + "lifecycle::example", owner + "poll::example", inbox + "targets::example",
                     owner + "fixture::example", owner + "lifecycle::persistence::example",
                     sender + "geometry::example", sender + "updates::example",
                     sender + "collaboration::automation::example", sender + "collaboration::guard::example",
                     sender + "collaboration::example", sender + "collaboration::default_collaboration::example",
                     sender + "groups::stopping::guard::example", sender + "source::png_legacy::example",
                     sender + "tls::native_sender_menu_create_checkpoint_and_restart_keep_stable_binding"):
            self.assertRegex(name, auth)
        for name in (owner + "visible::projection_offline_visible_false_receipt_preserves_image_and_original_journal",
                     owner + "display_recovery::projection_display_recovery_denied_read_never_reaccepts_or_reports",
                     owner + "unknown::example", owner + "reattach::example", owner + "lifecycle::persistence::visible::example",
                     sender + "joint::example", sender + "joint::collaboration::focus::example",
                     sender + "collaboration::unknown::example", sender + "geometry::visible::example",
                     sender + "source::unknown::example", sender + "groups::stopping::visible::example",
                     "desktop::export_job::options_panel::tests::example",
                     "desktop::application::tray_tests::example"):
            self.assertNotRegex(name, auth)

        cpu = fixture_patterns("otter-native", groups[4])
        private = fixture_patterns("otter-native", groups[5])
        models = fixture_patterns("otter-native", groups[6])
        naming = fixture_patterns("otter-native", groups[7])
        self.assertEqual(groups[8], "binary_id(=otter-native) & test(=desktop::application::chrome::keyboard::tests::"
                         "external_focus_and_host_destruction_retire_without_changing_foreground)")
        isolated = fixture_patterns("otter-native", groups[9], count=4)
        history_pins = fixture_patterns("otter-native", groups[10])
        panels_sync = fixture_patterns("otter-native", groups[11])
        app_patterns = (auth, cpu, private, models, naming, isolated, history_pins, panels_sync)
        app = "desktop::application::"
        checkpoint = "workspace_checkpoint::tests"
        remote = "remote_live::resources::tests"
        settings = "naming_import::tests"
        autosave = settings + "::save_tests::update_tests::autosave_tests"
        art = settings + "::local_art_tests"
        snapshot = "projection_sender::scope::snapshot"
        windows = "chrome::tests::window_tests"
        drag = windows + "::move_tests::drag_tests"
        freeze = "live::freeze::tests::"
        receiver = "authorization::tests::projection_inbox::receive_owner::"
        continuous = receiver + "display_recovery::continuous"
        for name in (app + windows + "::refresh_tests::moving_one_host_does_not_reset_stationary_port_regions",
                     app + windows + "::stationary_tests::parked_pin_hands_composite_to_host_before_annotation_press",
                     owner + "visible::presentation::projection_present_hidden_group_cannot_authorize_displayed"):
            self.assertRegex(name, panels_sync)
        for name in (app + drag + "::connection_cache_redraws_changed_endpoints_and_clears_removed_lines",
                     app + freeze + "menu_freezes_current_pixels_with_same_identity_and_stops_only_after_publish",
                     app + freeze + "save::live_save_receipt_rechecks_geometry_after_worker_delivery",
                     app + freeze + "recycle::live_recycle_explicit_discard_can_close_unframed_old_workspace_without_library_write",
                     app + freeze + "checkpoint::first_frame_is_saved_once_stream_changes_do_not_write_and_static_recovery_keeps_graph",
                     app + freeze + "checkpoint::autosave::file_autosave_waits_for_first_frame_then_saves_only_model_changes",
                     app + "live::shutdown::tests::shutdown_pumps_synchronous_worker_messages_and_preserves_quit",
                     app + remote + "::real_loom::descriptor_accepts_limit_and_rejects_larger_input",
                     owner + "visible::presentation::projection_present_first_frame_binds_empty_rulers_without_invalidating_saved_pixels"):
            self.assertRegex(name, isolated)
        for pattern, modules in (
            (cpu, ["live::tests", "live::surface_shutdown::tests", "live::surface_journal::tests",
                   "live::wait::tests", "live::freeze::job::tests", "live::freeze::tests::cpu_save",
                   "save_snapshot::assemble::tests::extensions", "save_snapshot::images::cache",
                   "save_snapshot::assemble::roundtrip_tests::high_zoom", "save_snapshot::job::tests"]),
            (private, [checkpoint, checkpoint + "::session_end", checkpoint + "::scope",
                       checkpoint + "::projection_receive::checkpoint::cleanup",
                       remote, remote + "::inline", remote + "::attach_images"]),
            (models, ["chrome::model::tests", "chrome::draw::frame_tests", "chrome::tests",
                      "projection_sender::continuous::schedule::tests", "projection_sender::cleanup::tests",
                      "projection_sender::scope::content::tests", snapshot + "::provenance_tests",
                      snapshot + "::protected_source::tests"]),
            (naming, [settings, settings + "::art_issuer_tests", settings + "::save_tests",
                      autosave, autosave + "::profile_tests", autosave + "::cache_tests", art,
                      art + "::images_tests::canvas_tests", art + "::ports_tests::visibility",
                      art + "::offline_tests", art + "::trigger_tests"]),
            (isolated, [windows, windows + "::close_tests", windows + "::move_tests", windows + "::atomic_tests",
                        "chrome::tests::wipe", "chrome::keyboard::tests", "chrome::disclosure::tests",
                        "chrome::parameter_rail::tests::backdrops",
                        freeze + "display", freeze + "refresh", freeze + "workspace",
                        freeze + "group_name", freeze + "checkpoint::lifecycle",
                        freeze + "checkpoint::exit", freeze + "checkpoint::exit::failure", freeze + "checkpoint::exit::intent",
                        "live::freeze::tests::links", remote + "::live_source"]),
            (history_pins, ["history::tests", "history::worker::tests", "history::restore_tests",
                            "history::window::drag::tests", "history::window::viewport_tests",
                            "pin_arrange::tests::stitch_entry", "pin_arrange::compare::window::tests::art",
                            "pin_arrange::compare::spatial_tests::hwnd_tests",
                            "pin_arrange::compare::spatial_exec::settle::status_tests"]),
            (panels_sync, ["chrome::parameter_rail::tests", "chrome::ports::tests::inline",
                           "chrome::drawer::tests::pin_settings", "chrome::candidate_auxiliary::tests",
                           "chrome::parameter_rail::disclosure_windows", "chrome::ports::dialog::tests",
                           receiver + "visible::cleanup", receiver + "display_recovery::activity", continuous,
                           continuous + "::polling", continuous + "::editing::submit::resolution"]),
        ):
            for module in modules:
                name = app + module + "::example"
                self.assertEqual([p for p in app_patterns if re.search(p, name)], [pattern], name)
                for candidate in app_patterns:
                    self.assertNotRegex("other::" + name, candidate)
                    self.assertNotRegex(app + module + "::unknown::example", candidate)
        for module in (drag, windows + "::cursor_tests", windows + "::refresh_tests", windows + "::handoff_tests",
                       "chrome::parameter_rail::disclosure_windows::reentry",
                       windows + "::stationary_tests", "history::window::clipboard", "pin_arrange::compare::joint",
                       receiver + "display_recovery", receiver + "visible", receiver + "reattach",
                       settings + "::shortcut_transactions", art + "::live_source_tests", art + "::ports_tests",
                       art + "::package_tests", art + "::package_tests::sdk_tests", "projection_sender::tests::joint",
                       "live::shutdown::tests", "live::freeze::tests", freeze + "checkpoint::crash",
                       freeze + "save", freeze + "recycle", freeze + "checkpoint",
                       freeze + "checkpoint::autosave", freeze + "add_art", freeze + "groups", freeze + "pin",
                       "save_snapshot::assemble::pin_layer_tests::perf", checkpoint + "::text_card",
                       checkpoint + "::geometry", checkpoint + "::crash", checkpoint + "::exit_scene",
                       remote + "::forms", remote + "::javascript", remote + "::javascript_input",
                       remote + "::live_source::interaction", remote + "::live_source::observation",
                       remote + "::live_viewer", remote + "::live_viewer::interaction", remote + "::real_loom",
                       "authorization::tests::projection_inbox::receive_owner::visible::presentation"):
            for pattern in app_patterns:
                self.assertNotRegex(app + module + "::example", pattern)
        for name in (owner + "visible::presentation::projection_present_old_frame_cannot_authorize_replaced_image",
                     app + freeze + "save::live_save_receipt_rechecks_opacity_after_worker_delivery",
                     app + freeze + "recycle::live_recycle_close_and_menu_preserve_frame_until_commit_and_restore_from_library",
                     app + freeze + "checkpoint::checkpoint_does_not_change_manual_target_or_dirty_and_new_static_edit_takes_current_frame",
                     app + freeze + "freeze_uses_commit_time_image_region_after_live_move_and_resize",
                     app + windows + "::refresh_tests::default_renderer_zoom_preserves_current_viewport_and_border_surface",
                     app + windows + "::stationary_tests::translucent_idle_reuses_one_frame_and_refreshes_opacity_without_blocking_save"):
            for pattern in app_patterns:
                self.assertNotRegex(name, pattern)


if __name__ == "__main__":
    unittest.main()
