"""Behavioral tests for CI test-tier selection and 5-release full-suite cadence."""
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("ci_test_tier", ROOT / "scripts/ci_test_tier.py")
TIER = importlib.util.module_from_spec(SPEC)
with patch.object(sys, "path", [str(ROOT / "scripts"), *sys.path]):
    SPEC.loader.exec_module(TIER)

TAGS_4 = ["v0.2.30", "v0.2.31", "v0.2.32", "v0.2.33", "V0.2.1", "V0.1.5", "archive/webview-main"]
TAGS_5 = [*TAGS_4, "v0.3.1"]
TAGS_9 = [*TAGS_5, "v0.3.2", "v0.3.3", "v0.3.4", "v0.3.5"]


class ReleaseMilestoneTests(unittest.TestCase):
    def test_counts_only_official_lowercase_semver_tags_across_minor_bumps(self):
        # 5th public release (v0.2.30..v0.2.33 -> v0.3.1) triggers milestone even though patch == 1.
        self.assertEqual(TIER.release_ordinal("0.3.1", TAGS_4), (5, True))
        self.assertEqual(TIER.release_ordinal("v0.3.1", TAGS_5), (5, True))
        # Ordinary releases #6..#9 run slim.
        self.assertEqual(TIER.release_ordinal("0.3.2", TAGS_5), (6, False))
        self.assertEqual(TIER.release_ordinal("0.3.5", TAGS_9), (9, False))
        # 10th release triggers milestone whether patch bumps (0.3.6) or minor bumps (0.4.0).
        self.assertEqual(TIER.release_ordinal("0.3.6", TAGS_9), (10, True))
        self.assertEqual(TIER.release_ordinal("0.4.0", TAGS_9), (10, True))

    def test_historical_tag_ordinal_is_idempotent_when_newer_tags_exist(self):
        # Re-evaluating v0.3.1 after v0.3.2..v0.3.5 exist still yields ordinal 5 (milestone=True).
        self.assertEqual(TIER.release_ordinal("0.3.1", TAGS_9), (5, True))
        self.assertEqual(TIER.release_ordinal("0.3.2", TAGS_9), (6, False))

    def test_rejects_malformed_or_four_part_versions(self):
        for bad in ("", "V0.3.1", "0.3.1.2", "v01.2.3", "0.3", "main"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                TIER.parse_semver(bad)


class TierDecisionTests(unittest.TestCase):
    def test_docs_only_skips_native_tests_even_at_milestone_version(self):
        result = TIER.decide_tier(
            {"docs_only": True, "paths": ["README.md"]},
            {"publicVersion": "0.3.1", "internalRevision": 0},
            TAGS_4,
        )
        self.assertEqual(result["tier"], "skip")
        self.assertEqual(result["filter"], "")

    def test_internal_revisions_run_slim_unless_manually_forced(self):
        scope = {"docs_only": False, "paths": ["native/src/surface_svg_tests.rs"]}
        version = {"publicVersion": "0.3.1", "internalRevision": 10}
        slim = TIER.decide_tier(scope, version, TAGS_5, force_full=False)
        self.assertEqual(slim["tier"], "slim")
        subcrates = json.loads((ROOT / "scripts/native-candidate/workspace-subcrates.json").read_text(encoding="utf-8"))
        self.assertIn("otter-core", subcrates)
        self.assertIn("otter-updater", subcrates)
        for name in subcrates:
            self.assertEqual(slim["filter"].count(f"package({name})"), 1, name)
        self.assertIn("binary(integration)", slim["filter"])
        self.assertIn("surface_", slim["filter"])

        forced = TIER.decide_tier(scope, version, TAGS_5, force_full=True)
        self.assertEqual(forced["tier"], "full")
        self.assertEqual(forced["filter"], "")

    def test_public_release_runs_full_every_fifth_release_and_slim_otherwise(self):
        scope = {"docs_only": False, "paths": ["version-state.json"]}
        sixth = TIER.decide_tier(scope, {"publicVersion": "0.3.2", "internalRevision": 0}, TAGS_5)
        self.assertEqual(sixth["tier"], "slim")
        self.assertFalse(sixth["milestoneRelease"])
        self.assertEqual(sixth["releaseOrdinal"], 6)

        tenth = TIER.decide_tier(scope, {"publicVersion": "0.4.0", "internalRevision": 0}, TAGS_9)
        self.assertEqual(tenth["tier"], "full")
        self.assertTrue(tenth["milestoneRelease"])
        self.assertEqual(tenth["releaseOrdinal"], 10)
        self.assertEqual(tenth["filter"], "")

    def test_portable_models_keep_their_host_consumers(self):
        for module, dependency in (
            ("core/src/capture_selection", "capture_"),
            ("core/src/image_split_page", "export_"),
            ("media/src/pin_edge_window", "live_"),
            ("media/src/pin_edge_window_tests", "live_"),
            ("media/src/pin_wheel_window", "live_"),
            ("media/src/pin_wheel_window_tests", "live_"),
            ("core/src/pin_settings_geometry", "desktop::"),
            ("runtime/src/annotation_input", "desktop::"),
            ("runtime/src/annotation_input_tests", "desktop::"),
            ("runtime/src/redaction_ocr_snap", "desktop::"),
            ("runtime/src/highlighter_ocr_snap", "desktop::"),
            ("media/src/capture_frozen", "capture_"),
            ("media/src/capture_frozen_tests", "capture_"),
            ("media/src/capture_selector_input", "capture_"),
            ("media/src/capture_windows", "capture_"),
            ("media/src/file_naming_export", "export_"),
            ("interaction/src/export_panel", "export_"),
            ("interaction/src/capture_delay_seconds", "capture_"),
            ("interaction/src/scrollbar_motion", "native_menu"),
            ("interaction/src/parameter_number", "desktop::"),
            ("interaction/src/toolbar_placement", "desktop::"),
            ("interaction/src/toolbar_placement_tests", "desktop::"),
            ("interaction/src/workspace_chrome_keyboard_model", "desktop::"),
            ("media/src/local_ocr_formula", "ocr_selection"),
            ("media/src/local_ocr_math_regions", "local_ocr"),
        ):
            with self.subTest(module=module):
                filt = TIER.slim_filter_for_paths([f"native/otter-{module}.rs"])
                self.assertIn(dependency, filt)
                self.assertIn("package(otter-interaction)", filt)
                self.assertEqual(filt.count("desktop::"), 1)
        self.assertIsNone(TIER.slim_filter_for_paths(["native/otter-interaction/src/lib.rs"]))

    def test_menu_geometry_keeps_the_host_cascade_and_media_tests(self):
        original = TIER.slim_filter_for_paths(["native/src/native_menu_layout.rs"])
        self.assertIn("package(otter-media)", original)
        self.assertIn("native_menu", original)
        for stem in ("layout", "panel_columns", "scrollbar"):
            path = f"native/otter-media/src/native_menu_{stem}.rs"
            with self.subTest(path=path):
                self.assertEqual(TIER.slim_filter_for_paths([path]), original)
                self.assertIsNone(TIER.slim_filter_for_paths([path + ".extra"]))

    def test_local_selection_uses_ci_decision_without_publishing_ci_outputs(self):
        version = {"publicVersion": "0.3.9", "internalRevision": 1}
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            old = Path.cwd()
            os.chdir(root)
            try:
                Path("version-state.json").write_text(json.dumps(version), encoding="utf-8")
                for paths in ([], ["README.md"], ["native/src/desktop/export_tests.rs"], ["native/Cargo.toml"]):
                    with self.subTest(paths=paths), patch.object(TIER, "local_paths", return_value=paths), \
                            patch.object(TIER, "git_public_tags", return_value=[]), \
                            patch.dict(os.environ, GITHUB_OUTPUT=str(root / "output")), \
                            patch("sys.stdout", new_callable=io.StringIO) as out, patch("sys.stderr", io.StringIO()):
                        if not paths or paths == ["README.md"]:
                            with self.assertRaises(SystemExit):
                                TIER.main(["--local-changes"])
                        else:
                            self.assertEqual(TIER.main(["--local-changes"]), 0)
                            expected = TIER.decide_tier({"paths": paths, "docs_only": False}, version, [])
                            self.assertEqual(json.loads(out.getvalue()), expected)
                        self.assertEqual(list(root.iterdir()), [root / "version-state.json"])
            finally:
                os.chdir(old)

    def test_side_panels_include_their_non_desktop_contracts(self):
        for module, dependency in (
            ("tray_library_flyout_input", "native_menu"),
            ("scrollbar_motion", "native_menu"),
            ("loom_mcp_pointer_prompt", "loom_mcp|mcp_context"),
            ("pin_targets_entries", "projection_|device_"),
            ("quick_access_dock", "quick_access_|capture_|session_|settings_"),
        ):
            with self.subTest(module=module):
                filt = TIER.slim_filter_for_paths([f"native/src/desktop/{module}.rs"])
                self.assertIn(dependency, filt)
                self.assertIn("desktop::", filt)

    def test_locale_checks_keep_the_host_and_the_library(self):
        # Resource changes affect arbitrary UI. No new slim route for changed catalogs.
        for path in ("native/assets/locales/en/menus.ftl", "native/assets/locales/zh-Hans/native.ftl",
                     "native/otter-ui-text/build.rs", "native/otter-ui-text/src/ui_text.rs"):
            with self.subTest(path=path):
                self.assertIsNone(TIER.slim_filter_for_paths([path]))
        filt = TIER.slim_filter_for_paths(["native/src/native_menu_uia.rs"])
        self.assertIn("package(otter-ui-text)", filt)
        self.assertIn("native_menu", filt)

    def test_session_writer_selects_its_library_and_host_consumers(self):
        base = "native/otter-runtime/src/session_"
        for stem in ("placement", "placement_inverse", "vector_alpha_tests", "vector_path_tests",
                     "vector_write", "vector_write_cancel_tests", "vector_write_frame", "vector_write_frame_tests",
                     "vector_write_inpaint", "vector_write_mapping", "vector_write_mapping_tests",
                     "vector_write_order", "vector_write_tests"):
            with self.subTest(stem=stem):
                filt = TIER.slim_filter_for_paths([base + stem + ".rs"])
                for consumer in ("package(otter-runtime)", "session_", "settings_", "projection_", "capture_history", "desktop::"):
                    self.assertIn(consumer, filt)
        for other in ("vector_write_new.rs", "vector_write.rs.extra", "parameters.rs", "vectors.rs"):
            self.assertIsNone(TIER.slim_filter_for_paths([base + "placement.rs", base + other]))

    def test_mixed_domain_mapping_adds_the_broad_desktop_filter_once(self):
        filt = TIER.slim_filter_for_paths([
            "native/src/loom_bridge_client.rs",
            "native/src/desktop/export_tests.rs",
            "native/src/desktop/pin_escape_tests.rs",
        ])
        for expected in ("loom_|art_", "capture_|clipboard_|export_", "desktop::"):
            self.assertIn(expected, filt)
        self.assertEqual(filt.count("desktop::"), 1)
        self.assertNotIn("pin_escape_tests", filt)

    def test_only_slim_selections_with_the_measured_hot_domain_use_balance(self):
        for path, mode in (
            ("native/src/desktop/pin_escape_tests.rs", "balance"),
            ("native/src/projection_inbox.rs", "balance"),
            ("native/src/surface_svg_tests.rs", "hash"),
            ("native/src/loom_bridge_client.rs", "hash"),
            ("version-state.json", "hash"),
        ):
            with self.subTest(path=path):
                filt = TIER.slim_filter_for_paths([path])
                self.assertEqual(TIER.shard_mode("slim", filt), mode)
        self.assertEqual(TIER.shard_mode("full", ""), "balance")

    def test_wave3_paths_select_slim_with_expected_filters(self):
        for path, needle in (
            ("native/otter-core/src/quick_access_layout.rs", "quick_access_"),
            ("native/src/desktop/quick_access_dispatch.rs", "quick_access_"),
            ("native/src/desktop/record_webcam_playback.rs", "record_"),
            ("native/otter-record-ui/src/record_webcam_playback.rs", "record_"),
            ("native/otter-capture-ui/src/capture_region.rs", "capture_"),
            ("native/otter-relay-ui/src/composition_relay.rs", "live_"),
            ("native/src/desktop/sop_review_fields.rs", "sop_"),
            ("native/src/desktop/record_auto_zoom_export_tests.rs", "record_"),
            ("native/src/desktop/long_capture_sidecar_ui.rs", "long_capture_"),
            ("native/src/desktop/inpaint_and_ocr_inline_tests.rs", "inpaint_"),
            ("native/src/desktop/sop_tests.rs", "sop_"),
            ("native/src/native_barcode.rs", "native_barcode"),
            ("native/otter-media/src/native_barcode_symbols.rs", "package(otter-media)"),
            ("native/otter-core/src/native_ocr_codes.rs", "local_ocr"),
            ("native/otter-core/src/cli_protocol_wire.rs", "otter_cli_"),
            ("native/otter-core/src/ai_vision_optimize_tests.rs", "ai_clipboard"),
            ("native/otter-core/src/wave3_prefs_w36.rs", "w36_tests"),
            ("native/otter-core/src/shortcut_policy_tests.rs", "package(otter-core)"),
            ("native/src/app_settings_network_tests.rs", "settings_"),
            ("native/src/desktop/preferences_w36_tests.rs", "preferences_"),
            ("native/src/desktop/vault_export.rs", "vault_export"),
            ("native/src/cli_client.rs", "otter_cli_"),
            ("native/src/desktop/ai_vision_handoff_tests.rs", "ai_vision"),
        ):
            decision = TIER.decide_tier(
                {"docs_only": False, "paths": [path]},
                {"publicVersion": "0.3.8", "internalRevision": 1},
                [],
            )
            self.assertEqual(decision["tier"], "slim")
            self.assertIn(needle, decision["filter"])
            if path.startswith("native/src/desktop/"):
                self.assertIn("desktop::", decision["filter"])

    def test_domain_regex_matches_nested_names_without_filename_inference(self):
        for path, name in (
            ("native/src/surface_svg_bidi_tests.rs", "image_decode::surface::tests::svg::bidi::case"),
            ("native/otter-media/src/native_barcode.rs",
             "native_barcode::tests::decodes_synthetic_qr_and_marks_uri_inert"),
            ("native/otter-core/src/native_ocr_codes.rs",
             "desktop::local_ocr_job::tests::unified_offline_pass_emits_qr_text_without_overlay_cards"),
            ("native/otter-core/src/local_ocr_scheduler.rs",
             "desktop::local_ocr_job::input_tests::offline_ocr_single_click_survives_message_settlement_and_commits"),
            ("native/src/desktop/ocr_selection_menu.rs",
             "desktop::context_menu::selection::ocr_selection_menu_distinguishes_code_selection_and_web_links"),
            ("native/src/desktop/extension_ocr_selection.rs",
             "desktop::extension_commands::selection::ocr_selection_named_input_does_not_disclose_document_or_other_rows"),
            ("native/src/desktop/extension_ocr_selection_tests.rs",
             "desktop::extension_commands::tests::selected::ocr_selection_authorizes_only_selected_text_without_installing_attachment"),
            ("native/otter-core/src/cli_protocol.rs",
             "desktop::application::import::otter_cli_pin::positioned_pin_joins_one_group_and_locked_rejection_keeps_workspace_unchanged"),
            ("native/otter-core/src/ai_vision_optimize.rs",
             "desktop::ai_clipboard_handoff::vision_tests::ai_vision_handoff_trims_resizes_optimal1568_remaps_callout_and_respects_private_mode"),
            ("native/otter-core/src/wave3_prefs.rs",
             "desktop::preferences_dialog::w36_tests::naming_vault_rows_and_general_ai_vision_row_fit_and_toggle_cleanly"),
            ("native/src/app_settings_network.rs",
             "app_settings_document::network::tests::network_proxy_and_runtime_prefs_round_trip_and_validate"),
            ("native/src/desktop/parameter_panel_transaction_tests.rs",
             "desktop::document_window::parameter_panel::tests::transactions::ports_run_json_validation_and_external_refresh_enforce_stamps"),
        ):
            filt = TIER.slim_filter_for_paths([path])
            self.assertRegex(name, re.search(r"test\(/(.*?)/\)", filt)[1])

    def test_formula_changes_include_selection_and_clipboard_consumers_across_crates(self):
        # Rust module paths can differ from the file stems.
        consumers = (
            "desktop::clipboard::clipboard_html::tests::formula_copy_publishes_both_formats_once_and_stops_on_sequence_change",
            "desktop::context_menu::selection::ocr_selection_menu_shows_translation_without_library_and_splits_copy_only_for_formula_capability",
            "desktop::extension_commands::tests::selected::ocr_selection_translation_offline_guides_to_settings_without_sending_or_queueing",
            "desktop::extension_commands::formula::work::tests::ocr_selection_formula_stitches_mixed_lines_instead_of_plugin_order",
            "desktop::extension_visuals::input::tests::ocr_selection_formula_is_an_atomic_box_and_never_opens_an_editor",
            "desktop::extension_visuals::input::tests::local_click_copies_only_the_displayed_text_node_with_original_newlines",
            "desktop::extension_input::tests::real_pin_text_drag_owns_capture_and_selection_without_moving_or_creating_annotations",
            "desktop::local_ocr_job::input_tests::ocr_selection_multiline_preserves_right_click_and_masks_in_one_undo",
        )
        for path in (
            "native/otter-core/src/structured_ocr_mathml.rs",
            "native/otter-core/src/structured_ocr_latex_symbols.rs",
            "native/otter-media/src/extension_visual_formulas.rs",
            "native/otter-media/src/extension_visual_structured_tests.rs",
            "native/src/surface_selection_ocr.rs",
            "native/otter-surface-engine/src/surface_selection_ocr.rs",
            "native/otter-surface-engine/src/surface_selection_ocr_geometry.rs",
            "native/src/desktop/ocr_selection_formula.rs",
            "native/src/desktop/ocr_selection_formula_work.rs",
            "native/src/desktop/extension_visual_input_tests.rs",
            "native/src/desktop/clipboard_html.rs",
            "native/src/desktop/ocr_selection_menu.rs",
            "native/src/desktop/extension_ocr_selection_tests.rs",
        ):
            with self.subTest(path=path):
                filt = TIER.slim_filter_for_paths([path])
                self.assertIsNotNone(filt)
                for clause in ("package(otter-core)", "package(otter-media)", "clipboard_html", "ui_text"):
                    self.assertIn(clause, filt)
                pattern = re.search(r"test\(/(.*?)/\)", filt)[1]
                for name in consumers:
                    self.assertRegex(name, pattern)

    def test_projection_inbox_keeps_live_and_host_projection_consumers(self):
        filt = TIER.slim_filter_for_paths(["native/otter-relay-ui/src/composition_projection_inbox.rs"])
        pattern = re.search(r"test\(/(.*?)/\)", filt)[1]
        self.assertRegex("desktop::application::authorization::tests::projection_inbox::desktop_menu_inbox_and_reject_wait_for_recorded_receipt_without_creating_identity", pattern)
        self.assertIn("live_", pattern)

    def test_uncertain_scope_and_mixed_shared_inputs_force_full(self):
        version = {"publicVersion": "0.3.1", "internalRevision": 11}
        for bad in (None, {}, {"paths": []}, {"docs_only": "false", "paths": ["README.md"]},
                    {"docs_only": True, "paths": ["README.md", "native/src/lib.rs"]},
                    {"docs_only": False, "paths": [3]}, {"docs_only": False, "paths": ["docs/a.md"]}):
            with self.subTest(bad=bad):
                self.assertEqual(TIER.decide_tier(bad, version, [])["tier"], "full")
        for path in ("native/Cargo.toml", "native/Cargo.lock", "native/build.rs", "native/src/lib.rs",
                     "native/otter-core/src/lib.rs", "native/otter-updater/src/lib.rs", "native/otter-updater/Cargo.toml",
                     "native/otter-session-store/src/lib.rs", "native/otter-surface-engine/src/lib.rs",
                     "native/otter-relay-loom/src/lib.rs",
                     "native/otter-desktop-kit/src/lib.rs", "native/otter-render-surface/src/lib.rs",
                     "native/otter-preferences-ui/src/lib.rs", "native/otter-surface-ui/src/lib.rs",
                     "native/otter-relay-ui/src/lib.rs", "native/otter-capture-ui/src/lib.rs",
                     "native/otter-record-ui/src/lib.rs",
                     "scripts/ci_test_tier.py", ".github/workflows/public-portable.yml"):
            with self.subTest(path=path):
                scope = {"docs_only": False, "paths": ["native/src/surface_svg_tests.rs", path]}
                self.assertEqual(TIER.decide_tier(scope, version, [])["tier"], "full")
        for rev in (True, "0", 0.5, -1):
            with self.assertRaises(ValueError):
                TIER.decide_tier({"docs_only": True, "paths": ["README.md"]},
                                 dict(version, internalRevision=rev), [])

    def test_cli_writes_github_output_and_supports_check_tag(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scope_file = root / "scope.json"
            ver_file = root / "version.json"
            out_file = root / "gh_out.txt"
            scope_file.write_text(json.dumps({"docs_only": False, "paths": ["native/src/live_job.rs"]}))
            ver_file.write_text(json.dumps({"publicVersion": "0.3.2", "internalRevision": 1}))
            old_cwd = Path.cwd()
            os.chdir(root)
            try:
                with patch.object(os, "environ", dict(os.environ, GITHUB_OUTPUT=str(out_file))), \
                        patch("sys.stdin", io.StringIO("\n".join(TAGS_5))):
                    rc = TIER.main([
                        "--scope-file", str(scope_file),
                        "--version-file", str(ver_file),
                        "--tags-stdin",
                    ])
                self.assertEqual(rc, 0)
                decision = json.loads((root / ".ci-test-tier.json").read_text(encoding="utf-8"))
                self.assertEqual(decision["tier"], "slim")
                self.assertIn("live_", decision["filter"])
                self.assertEqual(out_file.read_text(encoding="utf-8").splitlines(), [
                    f"tier={decision['tier']}",
                    f"reason={decision['reason']}",
                    f"filter={decision['filter']}",
                    "shard_mode=hash",
                ])

                buf = io.StringIO()
                with patch("sys.stdin", io.StringIO("\n".join(TAGS_9))), patch("sys.stdout", buf):
                    self.assertEqual(TIER.main(["--check-tag", "v0.4.0", "--tags-stdin"]), 0)
                checked = json.loads(buf.getvalue())
                self.assertEqual(checked, {"tag": "v0.4.0", "ordinal": 10, "milestone": True})
            finally:
                os.chdir(old_cwd)


if __name__ == "__main__":
    unittest.main()
