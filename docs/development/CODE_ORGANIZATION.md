# Code organization and development rules

This page maintains directory and code ownership. See the [current architecture](../architecture/overview.md)
for runtime boundaries, and the [contribution guide](../../CONTRIBUTING.md#development-and-verification)
and repository `AGENTS.md` for development and verification requirements.

| Directory | Responsibility |
| --- | --- |
| `native/otter-core` | Pure geometry, pixels, brush dynamics, cropping and basic wire-protocol value models; no Win32 window coupling. |
| `native/otter-media` | Screen and HDR color pipelines, Surface layout/rendering, and primitives for Live input and recovery connections. |
| `native/otter-runtime` | Vector annotations and editing history, workspace and Loom graph-parameter contracts, WGC window targets, and constrained HLSL/UIA/scrolling child-process runtimes. |
| `native/src/desktop` | Win32 HWNDs, message routing, visible state and Application lifecycle; external operations go to their owning worker or client. |
| `native/src` | Session persistence, Loom bridging/workflows, device projection, LiveRelay, Tile presentation, and Surface/Shader host composition; root re-exports keep subcrate call paths consistent. |
| `native/assets`, `native/build_support` | Application icons, native toolbar SVGs, embedded Fluent language catalogs, versioning and Windows resources. |
| `native/hover-hook` | Local Live hover-bridge DLL, built, verified and packaged with the same version as the EXE. |
| `native/tests/integration.rs`, `native/tests/suites`, adjacent `*_tests.rs` | Single-entry aggregated CLI/process contracts and module regressions; shared wire fixtures live in `native/tests/fixtures` or `protocol/fixtures`. |
| `scripts/native-candidate`, `scripts/tests`, `scripts/effective-code-lines*.mjs` | Provenance, packaging, runtime acceptance and effective-code-line checks; see [scripts](../../scripts/README.md). Only reproducible output belongs in temporary directories. |
| `third_party` | Pinned upstream code, patches and verifiable source provenance; no Otter business implementations. |

## Cross-module entry points

| Responsibility | Owning entry points |
| --- | --- |
| Editing budgets and cleanup after closing | Runtime `edit_worker_budget`; desktop `application_edit_retirement` and `application_output_retirement`. |
| Saving, recovery and workspace switching | Host `session_*`; desktop `application_save_*`, `application_restore_*` and `application_workflow_retirement`. |
| Restart checkpoint verification | `workspace_profile` owns the exclusive lease; `workspace_restart_checkpoint` pins the exact existing checkpoint. Hidden startup restores the verified buffer, checks its revision and never enters the resident desktop loop. |
| Loom connection and execution | Host `loom_local_connection_owner`, `loom_connection_task` and `loom_execution_tasks`; extension catalogs and commands retain separate owners. |
| Bundled offline Art | `desktop/art_bundled.rs` owns the closed first-party registry, ordered flat inputs and formal result publication. It neither registers external packages nor routes to Loom. |
| Whiteboard Live candidate | `desktop/whiteboard_live_candidate.rs` owns short-lived selection, same-frame masking, board composition and direct memory delivery. `live_relay_source_http` checks the publication identity and exclusive viewer membership; it does not attest an online receiver. |
| Region capture provenance | `otter-runtime/src/live_wgc_region_frame.rs` binds the physical region at presentation admission and stamps only newly copied WGC tiles. This is a capture generation, not whiteboard consent, mask coverage, or permission to send. |
| Projection and reception | Desktop `pin_settings_targets`; host `device_authorization_*` and `projection_*`; policy, journal and checkpoint are separate. |
| One-way resolved source | `application_projection_sender_snapshot` separates ordinary natural pixels from `application_projection_redacted_grid`, which can only use the redacted working surface. Upstream overlays do not become target-owned editable objects. |
| Startup and session privileges | Media `autostart` owns the ordinary Run entry. Windows handles manual elevation of the desktop; `elevation_status` reads its token for the tray and gates ordinary-session integrations. |
| Live capture, input and cleanup | Runtime `capture_wgc`, `live_texture` and `live_*`; host `live_relay_*`; desktop `composition_live_*`. |
| Constrained child processes | Media `bounded_worker_process` and `bounded_worker_token` own process/job lifetime and the ordinary-user token boundary; runtime `shader_hlsl_*`, host `surface_image_worker_session` and `surface_javascript_*` own payloads. |
| Window and menu caches | Desktop `annotation_cache`, `native_menu_panel_text` and `popup_frozen_*`; resources are reclaimed with their owning window, task or application slot. |
| Capture history | Host `capture_history*` owns persisted entries; desktop `capture_history_worker` serializes background work and `capture_history_previews` owns the open panel's decoded pixels. |
| Display language | Core `display_language`; host `ui_text*` and `assets/locales`; desktop `application_locale*` owns persistence and refresh. `loom_locale*` receives authenticated one-shot requests, never a second settings owner. |
| Built-in shortcuts | Core `shortcut_policy`; host `loom_shortcut_*` and `app_settings_shortcuts`; desktop `application_shortcut_*`, `shortcut_registry` and `fullscreen_watch`. Loom selects a device and edits a draft; it does not own local registration or the settings file. |
| Selection and image archiving | Core `capture_loupe_layout`, `color_format` and `capture_last_region`; desktop `capture_loupe_window`, `capture_loupe_sampler`, `capture_countdown` and `export_image_autosave`. `export_archive_directory` binds consent to fixed-local directory handles; `export_archive_file` stages and publishes without reopening the temporary file. Archive writes use output retirement, not settings autosave. |
| Static annotations and text cards | Runtime `editor_effect_rect`, `editor_serial_arrow` and `text_box_style`; desktop `clipboard_text_paste` validates the clipboard representation and `text_pin_builder` prepares content on the open worker. |
| Solid redaction | Core `solid_redact` computes opaque physical pixel spans; desktop `annotation_solid` writes them into the shared render target. `redaction_ocr_snap` consumes attachment geometry for a single draft. Editor style and session vectors retain the RGB value, not a detachable public bitmap layer. |
| Manual export canvas | Core `beautify_layout` admits the physical canvas and centers the source without resizing it. Desktop `beautify_panel` binds export controls to `export_preview`; the encoder wraps the committed composite, never the editable source. |
| Export style persistence | `export_beautify_preference` reads a bounded profile baseline and updates it only after the image commit, independently of document or Loom settings. |
| Region gestures | `capture_drag_gesture` owns physical-pixel geometry; `capture_selection` adapts both frozen-frame and realtime selectors without acquiring screen pixels. |
| Region release | Core `capture_commit_intent` maps release modifiers; `capture_action_bar` shares painted and clickable bounds. The host routes the selected action only after selector teardown. |
| Multi-pin stitch | `pin_stitch_dialog` collects layout and destination; `application_pin_stitch` revalidates selected displays and feeds the open or export worker. Core `image_stitch` lays out only flattened PBGRA buffers under a pixel lease. |
| Pixel comparison | `application_pin_compare` admits a selected pair or a connected Art result; `pin_compare_window` owns its protected HWND. Press **A** in this window to switch between top-left (default) and centered alignment. `pin_compare_view` uses the same core `image_diff` offsets for wipe, blink and heat, without resampling either source for comparison. Stitch and compare share one composed-display flattener. |
| Recording animation encoding | Core `anim_quantize` admits opaque BGRA and locates changed pixels. Media `record_anim_encode` streams indexed GIF deltas; `record_webp` writes lossless WebP deltas and merges stationary durations on a seekable staging stream. Neither opens capture or files. |
| Recording MP4 and opt-in audio | Media `record_mf_mp4` owns the H.264 sink; `record_mp4_audio` encodes authorized PCM to AAC without device access. The protected HUD defaults to silent. `record_worker` synchronizes capture and control edges; runtime `record_audio_session` owns bounded private PCM and `record_wasapi` opens only the selected endpoint. Audio failures abort; GIF/WebP are silent only. |
| Recording window raster geometry | Runtime `record_window_fit` samples physical window pixels and returns its exact integer transform with the fitted raster. `record_worker` carries the pair to admission, not into the encoded file. Geometry does not establish mask provenance or consent. |
| Recording session | Runtime `record_session` admits timed opaque frames before readback, excludes pauses, and owns the WebP staging lifecycle. `record_stage` pins local directories and exposes only a read-only result; cancellation or process exit discards private files. |
| Transient whiteboard | Core `laser_trail` bounds and expires laser points. Desktop `whiteboard_overlay` owns the modal HWND, timer and composition resources. `whiteboard_laser` routes focused messages and temporary input pass-through; `whiteboard_ink` reuses the bounded Editor/annotation path. `whiteboard_toolbar` paints and hit-tests the same client rectangles. `whiteboard_handoff` owns committed vectors only across explicit retirement and a single target-bound confirmation. No capture or export backend. |
| Structured OCR | Core `structured_ocr_export` owns bounded grid expansion and inert serialization; media `extension_visual_structured` validates declared, versioned results. Desktop `extension_structured_input` checks source/consent and reuses archive publication; `extension_structured_dialog` routes protected preview actions, `extension_structured_layout` owns controls and `extension_structured_grid` owns logical cell painting and selection. |
| Local recording action hints | `presentation_input_hud` shows only admitted Start/Resume actions on the excluded control strip. `record_hint_badge` paints its own child. `record_hint_consent` separately owns revocable permission for one local recording output, never persisted. Permission does not prove frame clearance: only tests composite hints over synthetic frames; the recorder does not burn them into output. No input observer, Live integration or protocol authority. |
| Region recording controls and exports | `record_entry` routes `capture.record` to fixed-region or explicit window selection. `capture_region_release_window` owns the protected selector lifetime; runtime `capture_wgc::recording` binds one window item and fits physical frames to the fixed canvas. `record_hud_window` positions the excluded controls. `record_preview` samples sealed thumbnails off-thread, `record_export_dialog` owns trim and format consent, and `record_export_codec` encodes that interval. `record_mp4_disk` limits all MF stream views; folder grant and no-overwrite publication remain separate. |
| Paged PNG export | `export_panel_template` declares the native controls; `export_panel_destination` confirms a settled preview. `export_split` writes exclusively from that flattened PNG; core `image_smart_split` chooses long-axis cut lines. |
| Review badges | Runtime `editor_stamp` handles mark selection and draft radius; the edit strip binds these to the serial tool. Reuses serial vector persistence and display/export painting. |
| Text callouts | `editor_callout` owns the world-space endpoint and four-side geometry. `annotation_callout_paint` routes the creation drag to the existing boxed-text editor and paints the leader in the shared text renderer. |
| Pin pixel ruler | `pixel_ruler_hud` gates local hover and presentation; `ruler_surface` reads two bounded strips from the submitted buffer. `pixel_ruler_geometry` maps their physical edges into ordinary export coordinates and uses `otter-core::pixel_edge_measure`. |
| Region element snapping | Core `rect_hierarchy` filters and navigates bounds. Runtime `capture_uia_geometry` runs inside `capture_uia_probe`'s Job-limited child; `capture_hover_session` owns asynchronous requests and cancellation. Desktop `capture_element_hover` maps the result into the realtime selector. |
| Pin interaction lock | Core `pin_lock_policy` combines independent locks for edit entry. Desktop `pin_lock_input` owns native lock gestures and display-only marks; the workspace carries `pinLocked`. |
| History and favorites search | Core `library_search_filter` matches bounded queries. `capture_history::Data::filter` returns slots to `capture_history_search` without copying thumbnails. Desktop `favorite_search` hosts `favorite_result_list`: the virtual list requests labels on demand and maps displayed rows back to the immutable frozen index. Disk reads and index construction do not run on each edit. |
| Boxed draft editing | `annotation_text` shapes document-unit glyphs. `text_box_draft` displays the same layout and maps cluster hits to the original Win32 EDIT buffer. Unboxed legacy annotations keep their original editing path. |
| Spotlight and magnifier | Runtime `editor_spotlight` and `editor_magnifier` own editable values and history. Desktop `annotation_spotlight` unions the mask; `annotation_magnifier` owns the redacted sample with a per-frame pixel lease. `display_snapshot` controls publication of settled edits. |
| Input transparency | Desktop `pin_click_through` owns window style/region changes; `pin_click_panels` checks panel lifetime and type. `application_pin_click` coordinates workspace recovery. |
| Local path leases | Media `install_file_leases` pins files and ancestor directories for archive output, checkpoint inspection and shader payload checks. |
| Desktop arrangement | Core `pin_arrange_math`, `pin_shake_gesture`; desktop `application_pin_arrange` and `pin_arrange_palette` validate stable window owners, custom gap spacing, and position undo, while `application_pin_shake` and `pin_shake_input` own temporary visibility. |
| Display export | Desktop `export_style` composes the frame; `export_save_dialog`, `export_save_template`, `export_preview` and `export_codec` own one-stop themed format/destination selection, bounded encoding and exact-size bytes. `capture_window_meta` samples only opted-in fields; `naming_context` consumes volatile capture identity, not current foreground state. |
| Export watermark | `watermark_dialog` edits a draft; `export_beautify_preference` commits both styles against one profile baseline. `export_watermark` and `watermark_glyphs` shape and stroke the safe expanded text on the final WIC surface. |
| Pin copy publication | `copy_job` prepares one result and admits at most one successor. `copy_publication` owns timer-driven contention recovery and confirmed receipts; `clipboard` alone transfers external formats. |
| Local CLI handoff | Desktop `ai_clipboard_handoff` binds one explicit pin-menu selection to its document, clipboard sequence and cache lease; `export_style` and `clipboard_cache` own PNG composition and admission. No Loom transport or editable clipboard publication. |

Keep detailed cancellation, capacity, input-validation and resource-lifetime constraints in the
owning modules and adjacent tests, not a running fix log here. NeuroDesign owns shared control
rendering and layout; Loom owns capability catalogs, execution and device authorization.
Otter integrates only through their contracts.

Split new code by responsibility, preferably into 100–250 effective lines. Files above 500 lines
require review under the repository's line-count gate; files above 700 require splitting.
Make test ownership and cleanup boundaries explicit. File moves or module splits must not change behavior.
