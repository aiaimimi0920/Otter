"""Select CI native test tier ('skip', 'slim', or 'full') and Nextest filterset."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from ci_change_scope import is_documentation, local_paths

SEMVER_RE = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
SEMVER_TAG_RE = re.compile("v" + SEMVER_RE.pattern)
FULL_RELEASE_CADENCE = 5

BASE_SLIM_CLAUSES = (
    "package(otter-capture-ui)",
    "package(otter-core)",
    "package(otter-desktop-kit)",
    "package(otter-interaction)",
    "package(otter-media)",
    "package(otter-preferences-ui)",
    "package(otter-record-ui)",
    "package(otter-relay-loom)",
    "package(otter-relay-ui)",
    "package(otter-render-surface)",
    "package(otter-runtime)",
    "package(otter-session-store)",
    "package(otter-surface-engine)",
    "package(otter-surface-ui)",
    "package(otter-ui-text)",
    "package(otter-updater)",
    "package(otter-live-hover-hook)",
    "binary(integration)",
)
ALWAYS_HOST_SMOKE = (
    "uia_select_system_relocation_preserves_selection_expand_and_change_queue",
    "javascript_foreground_guard_restores_owned_foreground_on_unwind",
    "device_authorization",
    "art_issuer_trust",
    "session_file_guard",
)
# Files extracted from desktop adapters keep their original host coverage.
PIN_WINDOW_INPUT = (
    "native/otter-media/src/pin_edge_window.rs",
    "native/otter-media/src/pin_edge_window_tests.rs",
    "native/otter-media/src/pin_wheel_window.rs",
    "native/otter-media/src/pin_wheel_window_tests.rs",
)
DESKTOP_CAPTURE_EXPORT = (
    "native/otter-core/src/capture_selection.rs",
    "native/otter-core/src/image_split_page.rs",
    "native/otter-media/src/capture_frozen.rs",
    "native/otter-media/src/capture_frozen_tests.rs",
    "native/otter-media/src/capture_selector_input.rs",
    "native/otter-media/src/capture_windows.rs",
    "native/otter-media/src/file_naming_export.rs",
)
SESSION_VECTOR_FILES = tuple(
    f"native/otter-runtime/src/session_{stem}.rs" for stem in (
        "placement", "placement_inverse", "vector_alpha_tests", "vector_path_tests",
        "vector_write", "vector_write_cancel_tests", "vector_write_frame", "vector_write_frame_tests",
        "vector_write_inpaint", "vector_write_mapping", "vector_write_mapping_tests",
        "vector_write_order", "vector_write_tests",
    )
)
DOMAIN_RULES = (
    # Session geometry and the writer also feed projection, capture history and desktop saves.
    (SESSION_VECTOR_FILES, "session_|settings_|projection_|capture_history"),
    # Edge motion is shared by static and Live pins. Preserve both host consumers.
    (PIN_WINDOW_INPUT, "live_"),
    # Changes to portable models still need their desktop consumers on CI.
    (("native/otter-interaction/src/parameter_number.rs", "native/otter-interaction/src/workspace_chrome_keyboard_model.rs",
      "native/otter-interaction/src/toolbar_placement.rs", "native/otter-interaction/src/toolbar_placement_tests.rs",
      "native/otter-core/src/pin_settings_geometry.rs",
      "native/otter-runtime/src/annotation_input.rs", "native/otter-runtime/src/annotation_input_tests.rs",
      "native/otter-runtime/src/redaction_ocr_snap.rs", "native/otter-runtime/src/highlighter_ocr_snap.rs"),
     "desktop::"),
    (("native/src/surface_", "native/src/desktop/surface_",
      "native/otter-surface-engine/src/surface_", "native/otter-surface-engine/src/image_decode",
      "native/otter-surface-engine/src/software_bitmap", "native/otter-relay-loom/src/surface_",
      "native/otter-surface-ui/src/surface_", "native/otter-surface-ui/src/tile_surface_isolation_",
      "native/otter-relay-ui/src/surface_",
      "third_party/resvg", "third_party/usvg",
      "third_party/tiny-skia", "third_party/roxmltree"), "surface_|image_decode::surface::"),
    (("native/src/live_", "native/src/desktop/composition_live",
      "native/otter-relay-loom/src/live_", "native/otter-relay-ui/src/composition_relay",
      "native/otter-relay-ui/src/composition_projection_inbox", "native/otter-relay-ui/src/live_relay_",
      "native/otter-relay-ui/src/relay_host_tests", "native/hover-hook/"), "live_"),
    (("native/src/loom_", "native/src/art_",
      "native/otter-relay-loom/src/loom_", "native/otter-relay-loom/src/art_"), "loom_|art_"),
    (("native/src/ai_flow_", "native/src/loom_image_",
      "native/otter-relay-loom/src/ai_flow_", "native/otter-relay-loom/src/loom_image_"), "ai_flow_|loom_image"),
    (("native/src/projection_", "native/src/device_",
      "native/otter-relay-loom/src/projection_", "native/otter-relay-loom/src/device_",
      "native/otter-session-store/src/projection_", "native/otter-relay-ui/src/composition_projection_inbox"), "projection_|device_"),
    (("native/src/session_", "native/src/app_settings", "native/src/settings_",
      "native/otter-session-store/src/session_", "native/otter-session-store/src/app_settings",
      "native/otter-session-store/src/settings_", "native/otter-session-store/src/unit_node_settings",
      "native/otter-relay-loom/src/session_workflow_"), "session_|settings_"),
    (("native/src/capture_", "native/src/clipboard_", "native/src/desktop/capture_",
      "native/otter-capture-ui/src/capture",
      "native/otter-session-store/src/capture_", "native/otter-session-store/src/clipboard_",
      "native/otter-session-store/src/cache_policy",
      "native/src/desktop/export_", "native/otter-interaction/src/export_panel.rs",
      "native/otter-interaction/src/capture_delay_seconds.rs", *DESKTOP_CAPTURE_EXPORT), "capture_|clipboard_|export_"),
    (("native/src/shader_", "native/otter-surface-engine/src/shader_"), "shader_"),
    (("native/src/tile_", "native/src/desktop/tile_", "native/otter-relay-loom/src/tile_",
      "native/otter-surface-ui/src/tile_"), "tile_"),
    (("native/src/native_menu", "native/otter-desktop-kit/src/native_menu",
      "native/otter-media/src/native_menu_layout.rs",
      "native/otter-media/src/native_menu_panel_columns.rs",
      "native/otter-media/src/native_menu_scrollbar.rs"), "native_menu"),
    # Side panels share capture/keyboard routing with the native cascade.
    (("native/src/desktop/tray_library_flyout", "native/src/desktop/scrollbar_motion",
      "native/src/desktop/popup_menu", "native/src/desktop/context_menu",
      "native/otter-interaction/src/scrollbar_motion.rs"), "native_menu"),
    (("native/src/desktop/loom_mcp_pointer",), "loom_mcp|mcp_context"),
    (("native/src/desktop/pin_settings_target", "native/src/desktop/pin_targets_"),
     "projection_|device_"),
    (("native/src/desktop/quick_access_", "native/otter-core/src/quick_access_"),
     "quick_access_|capture_|session_|settings_"),
    (("native/src/desktop/record_", "native/otter-record-ui/src/record_",
      "native/otter-record-ui/src/presentation_input_hud",
      "native/otter-record-ui/src/private_export_process"), "record_|settings_"),
    (("native/src/desktop/long_capture_",), "long_capture_|capture_|settings_"),
    (("native/src/desktop/inpaint_", "native/src/desktop/annotation_inpaint",
      "native/src/desktop/edit_property_inpaint", "native/src/desktop/local_ocr_inline"),
     "inpaint_|magic_inpaint|ui_simplify|translation_|edit_strip|edit_property|local_ocr"),
    (("native/src/desktop/sop_",), "sop_|tray|shortcut_|capture_"),
    (("native/src/native_barcode", "native/otter-relay-loom/src/native_barcode", "native/otter-media/src/native_barcode",
      "native/otter-core/src/native_ocr_codes", "native/src/desktop/local_ocr_", "native/otter-media/src/local_ocr_",
      "native/otter-core/src/local_ocr_scheduler", "native/src/desktop/ocr_selection_",
      "native/src/desktop/extension_ocr_selection", "native/src/desktop/silent_ocr_"),
     "native_barcode|local_ocr|ocr_selection|silent_ocr|otter_cli_"),
    # MathML and formula projection can change without a desktop diff. Select
    # their host consumers too, not only the foundational crate tests.
    (("native/otter-core/src/structured_ocr_mathml", "native/otter-core/src/structured_ocr_latex",
      "native/otter-media/src/extension_visual_formulas", "native/otter-media/src/extension_visual_structured",
      "native/src/surface_selection_ocr", "native/otter-surface-engine/src/surface_selection_ocr",
      "native/src/desktop/ocr_selection_formula",
      "native/src/desktop/clipboard_html", "native/src/desktop/ocr_selection_menu",
      "native/src/desktop/extension_ocr_selection", "native/src/desktop/extension_visual_input"),
     "ocr_selection|clipboard_html|extension_commands|extension_input|extension_visuals|extension_structured|"
     "local_ocr|surface_presentation::selection|native_menu|ui_text|translation_layer_paint"),
    (("native/otter-core/src/shortcut_policy_tests.rs",), "shortcut_|preferences_"),
    (("native/otter-core/src/wave3_prefs", "native/src/desktop/preferences_w36",
      "native/otter-preferences-ui/src/preferences_w36",
      "native/src/app_settings_network", "native/otter-session-store/src/app_settings_network"),
     "w36_tests|preferences_|vault_export|ai_clipboard|quick_access_|record_|long_capture_|sop_|settings_"),
    (("native/src/desktop/vault_export", "native/src/desktop/preferences_vault",
      "native/otter-preferences-ui/src/preferences_vault"),
     "vault_export|preferences_"),
    (("native/src/cli_client", "native/src/desktop/otter_cli_", "native/otter-core/src/cli_protocol"),
     "cli_client|otter_cli_"),
    (("native/otter-core/src/ai_vision_optimize", "native/src/desktop/ai_clipboard_", "native/src/desktop/ai_context_",
      "native/src/desktop/ai_vision_", "native/src/desktop/preferences_ai_vision",
      "native/otter-preferences-ui/src/preferences_ai_vision"),
     "ai_clipboard|ai_context|ai_vision|preferences_"),
    (("native/otter-preferences-ui/src/preferences_", "native/otter-preferences-ui/src/watermark_"),
     "preferences_|watermark_"),
    (("native/otter-render-surface/src/composition", "native/otter-render-surface/src/render_",
      "native/otter-render-surface/src/software_", "native/otter-render-surface/src/ruler_surface"),
     "desktop::"),
    (("native/otter-desktop-kit/src/modal_", "native/otter-desktop-kit/src/strip_theme",
      "native/otter-desktop-kit/src/modeless_theme", "native/otter-desktop-kit/src/chrome_skin",
      "native/otter-desktop-kit/src/dialog_controls", "native/otter-desktop-kit/src/color_",
      "native/otter-desktop-kit/src/clipboard_", "native/otter-desktop-kit/src/session_end",
      "native/otter-desktop-kit/src/export_archive_", "native/otter-desktop-kit/src/preview_dib",
      "native/otter-desktop-kit/src/shell_path", "native/otter-desktop-kit/src/unit_id",
      "native/otter-desktop-kit/src/window_input_event"),
     "desktop::"),
)


def parse_semver(version_text):
    text = version_text[1:] if version_text.startswith("v") else version_text
    match = SEMVER_RE.fullmatch(text)
    if not match:
        raise ValueError(f"Invalid three-part SemVer: {version_text!r}")
    return tuple(int(part) for part in match.groups())


def git_public_tags(repo_root):
    raw = subprocess.check_output(
        ["git", "tag", "--list", "v*"], cwd=repo_root, stderr=subprocess.PIPE, timeout=30
    ).decode("utf-8")
    return [line.strip() for line in raw.splitlines() if SEMVER_TAG_RE.fullmatch(line.strip())]


def release_ordinal(public_version, existing_tags, cadence=FULL_RELEASE_CADENCE):
    target = parse_semver(public_version)
    versions = {target}
    for tag in existing_tags:
        if SEMVER_TAG_RE.fullmatch(tag):
            parsed = parse_semver(tag)
            if parsed <= target:
                versions.add(parsed)
    ordered = sorted(versions)
    ordinal = ordered.index(target) + 1
    return ordinal, (ordinal % cadence == 0)


def slim_filter_for_paths(paths):
    host_patterns = list(ALWAYS_HOST_SMOKE)
    if not paths:
        return None
    for norm in paths:
        if is_documentation(norm) or norm == "version-state.json":
            continue
        matched = False
        for prefixes, pattern in DOMAIN_RULES:
            # An explicit file is not a family: foo.rs.extra must not inherit foo.rs coverage.
            if any(norm == prefix if prefix.endswith(".rs") else norm.startswith(prefix) for prefix in prefixes):
                matched = True
                if pattern not in host_patterns:
                    host_patterns.append(pattern)
        # #[path] and nested module aliases break filename -> test-name inference.
        portable = norm.startswith(("native/otter-interaction/src/", "native/otter-media/src/local_ocr_",
                                    *DESKTOP_CAPTURE_EXPORT, *PIN_WINDOW_INPUT, *SESSION_VECTOR_FILES))
        if norm.startswith("native/src/desktop/") or (portable and matched):
            matched = True
            if "desktop::" not in host_patterns:
                host_patterns.append("desktop::")
        if not matched:
            return None
    joined = "|".join(host_patterns)
    clauses = [*BASE_SLIM_CLAUSES, f"(package(otter-native) & test(/{joined}/))"]
    return " | ".join(clauses)


def decide_tier(scope_data, version_data, existing_tags, force_full=False):
    pub_ver = version_data["publicVersion"]
    internal_rev = version_data["internalRevision"]
    if not isinstance(pub_ver, str) or not SEMVER_RE.fullmatch(pub_ver):
        raise ValueError("publicVersion must be an unprefixed three-part SemVer")
    if type(internal_rev) is not int or internal_rev < 0:
        raise ValueError("internalRevision must be a non-negative integer")
    paths = scope_data.get("paths") if isinstance(scope_data, dict) else None
    valid = isinstance(paths, list) and bool(paths) and all(isinstance(p, str) and p for p in paths)
    docs = valid and all(map(is_documentation, paths))
    if not force_full and docs and scope_data.get("docs_only") is True:
        return {
            "tier": "skip",
            "reason": "documentation-only",
            "filter": "",
            "publicVersion": version_data["publicVersion"],
            "internalRevision": version_data["internalRevision"],
            "releaseOrdinal": None,
            "milestoneRelease": False,
        }
    filt = slim_filter_for_paths(paths) if valid and not docs and scope_data.get("docs_only") is False else None
    ordinal, milestone = (release_ordinal(pub_ver, existing_tags) if internal_rev == 0 else (None, False))
    if force_full:
        tier, reason = "full", "manual-force-full"
    elif internal_rev == 0 and milestone:
        tier, reason = "full", f"fifth-public-release-milestone(#{ordinal})"
    elif not filt:
        tier, reason = "full", "unknown-or-shared-impact"
    else:
        tier = "slim"
        reason = f"ordinary-public-release(#{ordinal})" if internal_rev == 0 else "daily-incremental-slim"
    return {
        "tier": tier,
        "reason": reason,
        "filter": filt if tier == "slim" else "",
        "publicVersion": pub_ver,
        "internalRevision": internal_rev,
        "releaseOrdinal": ordinal,
        "milestoneRelease": milestone,
    }


def shard_mode(tier, filter_expr):
    # These generated slim patterns include the measured receive-owner group.
    # Other slim domains keep a hash split instead of scheduling an empty lane.
    if tier == "full" or (tier == "slim" and any(
        name in filter_expr for name in ("desktop::", "projection_")
    )):
        return "balance"
    return "hash"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scope-file", default=".ci-change-scope.json", type=Path)
    parser.add_argument("--version-file", default="version-state.json", type=Path)
    parser.add_argument("--force-full", default="")
    parser.add_argument("--check-tag", default="")
    parser.add_argument("--tags-stdin", action="store_true")
    parser.add_argument("--local-changes", action="store_true")
    args = parser.parse_args(argv)
    repo_root = Path.cwd()
    tags = (
        [line.strip() for line in sys.stdin.read().splitlines() if line.strip()]
        if args.tags_stdin
        else git_public_tags(repo_root)
    )
    if args.check_tag:
        if not SEMVER_TAG_RE.fullmatch(args.check_tag):
            raise SystemExit(f"Invalid public release tag: {args.check_tag}")
        ordinal, milestone = release_ordinal(args.check_tag, tags)
        print(json.dumps({"tag": args.check_tag, "ordinal": ordinal, "milestone": milestone}))
        return 0
    if args.local_changes:
        paths = local_paths()
        if not paths or all(map(is_documentation, paths)):
            parser.error("No uncommitted product changes; omit -LocalChanges for the full inventory.")
        scope_data = {"docs_only": False, "paths": paths}
    else:
        try:
            scope_data = json.loads(args.scope_file.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            scope_data = {"docs_only": False, "paths": []}
    version_data = json.loads(args.version_file.read_text(encoding="utf-8-sig"))
    force = str(args.force_full).strip().lower() in {"true", "1", "yes"}
    decision = decide_tier(scope_data, version_data, tags, force_full=force)
    if args.local_changes:
        print(json.dumps(decision))
        return 0
    Path(".ci-test-tier.json").write_text(json.dumps(decision, indent=2) + "\n", encoding="utf-8")
    gh_out = os.environ.get("GITHUB_OUTPUT")
    if gh_out:
        with open(gh_out, "a", encoding="utf-8") as handle:
            handle.write(f"tier={decision['tier']}\n")
            handle.write(f"reason={decision['reason']}\n")
            handle.write(f"filter={decision['filter']}\n")
            handle.write(f"shard_mode={shard_mode(decision['tier'], decision['filter'])}\n")
    print(f"Selected test tier: {decision['tier']} ({decision['reason']})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
