# Otter architecture

独立更新与 Loom 管理的 Otter 共用 `LOOM_ASSET_LIBRARY_OTTER_PUBLISHER_KEY`（可信发布渠道提供的 32 字节 Ed25519 公钥，标准 Base64 含填充）。独立进程不依赖 Loom 信任库；更换公钥须更新本机配置并重启。配置后，R2 和外站均须签名；签名包不能自己提供信任依据。仅无配置且无签名时保留旧包兼容。`app_updater_publisher.rs` 验证 `otter`、资源 UUID、包括应用版本文件在内的有序文件表及实际提取的两个摘要，失败不交接替换。

Windows 独立版在「关于」页检查 AssetLibrary 的公开 Otter 清单。`LOOM_ASSET_LIBRARY_OTTER_APP_ID` 绑定完整应用标识，`LOOM_ASSET_LIBRARY_OTTER_APP_SOURCE` 可为 `r2`（默认）或 `external`；无标识时不请求网络，不退回 GitHub latest。外部 ZIP 仅接受对应版本的官方 GitHub Release 或 `LOOM_ASSET_LIBRARY_OTTER_SOURCE_HOST` 固定的 HTTPS 直链。使用现有代理设置，下载前重查候选，确认后只切换经过摘要与标准应用清单校验的两个运行文件。

Loom 有安装记录或位于标准安装目录时，即使离线也由 Loom 更新。非标准目录且从未启动的便携版可由 `LOOM_DESKTOP_EXE` 指定。双方只共享当前用户 `%LOCALAPPDATA%\Neuro\updates` 下的路径记录与 `otter.lock` 独占文件句柄，不共享账号凭据；独立助手退出等待结束后重新获锁、复查管理权，不能确认时不替换。删除已登记的 Loom 后，在「关于」页重新检查即可再次判断。

The pin menu's AI handoff exports a single flattened PNG to the managed cache. It does not grant an AI client access to the desktop or to a Loom context slot. The local command-line interface below is a separate entry point.

- **Wave 3 (W3-6) offline integrations**:
  - Standalone pin OCR, silent OCR and CLI file OCR share `local_ocr_offline::scan`. It combines `Windows.Media.Ocr` with a bounded luminance pass, linear readers and the locked `rxing` matrix readers. [Decoded codes](../features/QR_BARCODE_RECOGNITION.md) are inert data, not actions. Right-clicking a code takes precedence over overlapping text and offers only Copy and, for a validated HTTP(S) link, Open. No separate scan control is needed.
  - `local_ocr_idle_driver` schedules visible static pins via `local_ocr_scheduler`: 250 ms after creation/focus, 800 ms between background jobs, 1200 ms after editing. Explicit copy or masking cancels pending idle work. Scans share a single slot; the 12-scene cache is transient. Input-only text surfaces support click-to-edit and cross-row selection. Only the explicit Open action accepts a checked HTTP(S) target. Selected translation sends only the selection to authorized Loom; region translation delivers the pin before requesting any remote work.
  - Pure-local Vault Markdown direct export (`vault_export`, `preferences_vault`, `wave3_prefs::VaultExportPrefs`) validates fixed-local directory handles, writes PNG or lossless WebP atomically without overwrite, substitutes `{{name}}`/`{{stem}}` in a single pass, copies Markdown text, and runs directly from the pin context menu, Quick Access right-click menu, or bindable `pin.export-vault`.
  - Vault stems keep letters, numbers, dots, underscores and hyphens. Other characters become underscores before collision handling, so a window title cannot terminate a Markdown link. Both placeholders use the published filename.
  - Under `force_redaction`, Quick Access composites the selected card as a static pin without opening a window or adding a history entry. Vault output is staged off-thread; the UI checks policy, destination and owner again before publishing. A failed clipboard copy does not remove a saved file.
  - AI Coding visual token optimization (`otter-core::ai_vision_optimize`, `preferences_ai_vision`, `ai_clipboard_handoff`, `ai_context_bundle`) defaults to `Optimal1568` + solid-margin auto-trim solely for AI handoff (leaving ordinary Save/Copy untouched), adding `physicalSize`, `outputSize`, `dpiScalePct`, `logicalDipSize`, `solidMarginTrimmed`, and `normalizedTarget1000` inside non-private bundle metadata.

The Quick Access dock uses one anchor for its ear, cards and reserved toast space. OCR and quick-save progress and results follow the source card across position changes. Copy, quick save and drag-out leave locked and unlocked cards in place; only feedback expires. Clicking the handle opens the shelf until explicitly folded; hovering opens it on the configurable idle timer. Hover never registers a global Escape hotkey. The opt-in clipboard listener processes new external images and Unicode text in memory, not existing clipboard contents or files. It ignores Otter writes and monitoring exclusions, and stops during forced redaction. Text cards preview an excerpt but copy the original text. Recording notifications reserve the visible dock footprint. Direct Quick Access captures require history admission before eviction. The history FIFO reserves separate capacity for up to 20 shared dock images and four ordinary shots; saturation rejects the new direct capture without displacing existing ones.

Only pinned documents create an edit strip. Non-pinned documents retain host commands without an auxiliary tool window. Alt+E shares the strip layout and palette; queue failures retain the original draft and references for explicit retry. Tray library searches use native text input, and a pending group deletion can be undone before leaving the flyout.

The application owns one recording workflow independently of the initiating pin. The HUD follows the top or bottom edge of the recording frame, with the dimensions in its leading slot and menus anchored to their control. Selection and preparation are exclusive; once recording starts the modeless, capture-excluded HUD shares the host pump with ordinary screenshots and their new pins. Completion waits for any nested picker to unwind before staging or publishing. The editor is normal capturable desktop content. Preview painting commits the letterbox, video and badges together before updating hit testing.

Recording export maps cursor samples, camera frames and zoom edits through the trimmed timeline; the camera decoder retains the current frame, not a decoded recording. Editable captures keep a private camera track independent of pointer recording consent; direct MP4 still burns in the camera. Dragging the camera in the preview and adjusting its size override placement for the whole recording. Dragging an empty zoom track span creates a clip; clicking the picture adjusts its focus. Padding, radius and shadow sliders update the same settings used by the encoder. Large aspect-ratio changes fit both the canvas and its inner viewport within the 4K pixel budget. Panoramic capture remembers the crop preset and snapping preference, not manual edges.

Local OCR corrections are editable overlays in the workspace and Capture History vector sidecar, not evidence for a privacy decision. Only corrected rows and their geometry are retained, bound to the source revision and size. History opens a new document at revision zero. SOP capture checks the target before and after sampling and drains accepted steps before review. The review exports the current order, headings and notes. AI path and bundle copies use the saved resolution and trim preferences without a per-copy dialog.

Opening an OCR row preserves its source raster. Draft, committed pin and export share a font size and baseline calibrated from the original line and its visible ink. When a single-line insertion fits, Otter shifts unchanged pixel spans and draws only the additions in nearby ink colors. UI contrast adjustments do not recolor the screenshot. Longer text uses adjacent blank space, then wraps at the original line height without overwriting other content. Reflow or uncertain boundaries use normal replacement layout rather than splitting a glyph. Selection and caret are editor-only.

AI context excludes labels intersecting a privacy mask and labels whose corners or targets fall outside the final crop. `omittedLabels` counts these exclusions. Unknown mask geometry or more than 256 masks suppresses all labels rather than guessing which are visible.

### One-shot desktop capture

The tray and delay shortcut use one protected launcher. Only the mode and seconds are persisted. The launcher retains the chosen duration across activation changes without taking focus back. The modeless countdown updates only its progress strip between buffered whole-second paints and owns its timer and excluded windows until cancellation or expiry. After their destruction and the compositor fence, freeze mode selects from a single desktop snapshot; region-first mode samples the locked rectangle. Both deliver one delayed pin, never a shelf preset. Direct hotkeys instead use ordinary pin/shelf delivery. Repeating a region without preview requires an exact monitor layout; otherwise ordinary selection takes over.

### Local command-line interface

All commands require a running Otter in the same Windows session. The client preserves redirected output, otherwise attaching to the parent console without allocating a window. Append `--json` for a structured response on stdout.

```text
otter.exe capture --mode region|window|screen|last [--out <absolute-path>] [--copy] [--quick-access] [--ocr] [--redact] [--json]
otter.exe pin <absolute-image-path> [--group <name>] [--x <x> --y <y>] [--json]
otter.exe ocr <absolute-image-path> [--json]
otter.exe history --search <query> [--limit 20] [--json]
```

`region` uses the interactive selector; `last` needs a restorable region. Without an output flag, capture creates a pin. `--out` writes PNG without replacing an existing file. Inputs and outputs require local absolute paths outside protected directories. `ocr` returns `fullText`, `textBlocks` and `codes`. `history` searches the resident Capture History data (the existing local JSON store and OCR text, not a separate SQLite database); the limit is 1–100, default 20.

The pipe `\\.\pipe\Otter.Cli.v1.<UserSid>.<SessionId>` has a user-only DACL and rejects remote clients. Both endpoints check user SID, session and integrity. A little-endian length prefixes each JSON body (1–16384 bytes); an oversized reply is an error, not a truncated result. The worker waits on kernel events when idle and is cancelled and joined during shutdown.

Exit codes: `0` success, `1` operation or IPC error, `2` invalid arguments, `3` no resident instance, `4` `E_PRIVACY_POLICY_BLOCKED`. With `force_redaction`, silent capture outputs require `--redact`. Local redaction refuses unavailable or incomplete scans, missing text evidence and detected codes; review those captures interactively. OCR output is computed from the masked pixels.

`capture` reports the mode and chosen destination; `pin` returns the admitted unit ID and actual window origin. `ocr` includes the offline engine and elapsed time, with `text` and compact `blocks` aliases when they fit beside the canonical fields. `history` returns `total` and `truncated` for a bounded page of whole entries, including UTC `createdAt`, `size`, an excerpt and a nullable `originalPath`. It never exposes a pending original and is unavailable under forced redaction. The 16 KiB limit still applies to the whole wire response.

### Workspace

Otter is a Windows desktop application built from the `native/Cargo.toml` Cargo workspace (`otter-core`, `otter-interaction`,
`otter-media`, `otter-runtime`, `otter-ui-text`, `otter-updater`, `otter-live-hover-hook`, and host crate `otter-native`, with unified process contract tests in
`native/tests/integration.rs`). The process uses Win32 windows, WIC image codecs, Direct2D and DirectComposition.
Rendering uses the available GPU path with bounded fallback and recovery. `neuro-mini-ui` provides shared Win32
controls from an exact NeuroDesign Git commit. This page describes runtime responsibilities; the
[ownership map](../development/CODE_ORGANIZATION.md) locates their code.

The UI text library uses the core display-language type. It compiles the two
Fluent catalogs and resolves labels without the host's Win32 resource compiler
or JavaScript bootstrap. The desktop still applies language changes to existing
controls. The library reads host message references only during tests.

On Windows, `otter-media::native_menu_layout` supplies the same pixel rectangles
to menu painting, hit testing and accessibility. It consumes row flags and
dimensions, not menu handles or images. The host measures text with the panel's
fonts and owns navigation, input capture and command dispatch.

The host calls the dependency-free interaction library for F4 draft editing,
numeric and keyboard decisions, scrollbar motion and export geometry. It also
uses `toolbar_placement` for pin and board toolbar stacking, docking, tab bounds
and collapse timing. The host keeps Win32 input, focus, mouse capture, monitor
queries, actual font measurement and paint. Media builds offline
formula selection scenes from OCR boxes and pixels; the desktop still owns
recognition jobs and gestures. Core computes capture selection, pin sizing and
cancellable split-page copies from supplied inputs. Pin settings use one core
model for the displayed dimensions, edit limits and unchanged values. Core
also checks that the panel fits the supplied work area; the desktop reads DPI,
moves the window and records undo history. Media renders export names
from a supplied timestamp and naming context. The desktop samples the clock,
owns the pixel budget, and publishes files. Neither library calls the host.

Runtime owns both directions of the session vector format and the logical to
physical frame mapping. The session and projection writers share one layer
order plan. The host supplies text measurements and cancellation, validates
window metadata and publishes files. Existing host module paths re-export the
runtime types, including `session_window::Rect`.

Runtime shares annotation draft creation and constrained motion between pins
and the overlay board. Image presses respect the logical crop; shape drags
retain their original direction. The board keeps its own arrow, badge fill
and solid mask rules. Runtime maps bounded OCR boxes without retaining text.
The desktop selects the current recognition source, dispatches input and
commits on release. Missing snap geometry leaves manual editing available.

The standalone updater is a separate library, not a new process or shipped file.
It shares only core's proxy value model with the settings layer. The host owns
the update UI, cancellation and exit decision; client tests do not link the host.
Long capture also separates pure timing and sample decisions (core) from actual
frame acquisition, window lifetime and input dispatch (desktop).

Preferences keeps the HWND, timers and monitor queries on the desktop. Core
computes fitted placement, wheel progression and exact menu values. Core also
locates sensitive spans in source-image OCR boxes; an unreliable scan is not
a clean scan. The desktop maps these masks into the editable document. Media
owns the saved frame template and WIC / PBGRA beautification compositor, sharing
the pixel budget with desktop previews. Only the host persists profile changes.

Surface text layout and intrinsic measurement live beside the layout tree in
media. The same DirectWrite layout supplies selection geometry, font metrics
and the prepared text frame. The host re-exports these types and owns scene
presentation and window lifetime. Media tests do not depend on the host.

Preferences previews Graphite in its own window. Only a successful profile transaction publishes
`uiTheme` (`system`, `light`, or `dark`; absent means dark). The export footer uses the saved preference.
Windows appearance notifications update the resolved colors, not the saved choice or editable content.
Image pixels, compositing, export encoding, and command dispatch remain independent of the UI palette.
Quick Access cards, attached receipts, silent capture toasts and delay controls use the applied
palette. A palette change repaints an existing receipt without replacing the
action window. Toast surfaces refresh on the existing timer without extending the hold time.
Recording controls, countdown, frame header, save receipt and studio chrome also use the
applied palette. Repainting the same windows preserves the private capture
boundary, editable timeline and source pixels. Video gradients are content, not theme colors.
Device connection, Art confirmation and print preview refresh their existing controls in place.
The Art document keeps its scroll position; neither thumbnails nor paper inherit the window
palette. Copy MCP reference (`pin.copy-mcp`, unbound by default) queues a pointer request, not a push dialog. Its Graphite feedback
distinguishes a copied prompt, a failed clipboard handoff and a failed request without replacing the separate image receipt.

The startup path resolves the selected profile before a legacy workspace prompt or a standalone
Tile process can create a window. Live dialogs and Surface hosts subscribe for their HWND lifetime;
the same inputs, scroll positions, pending commands and native menus survive a repaint. Explicit
scene colors, pin pixels and swatch samples are never substituted by the host palette.

The pin and overlay edit strips pass static, tintable SVGs to the shared toolbar and menus.
Otter derives straight and curved arrow variants from the current creation style or each tool's
remembered profile. An arrow is a visual variant, not a separate command or dropdown entry.
[Graphite native controls](../development/WINDOWS_NATIVE_BUILD.md#graphite-native-controls) use the same saved preference for the strips, their popups, pin settings, parameter controls and candidate previews. Theme changes repaint existing controls without rebuilding text inputs, scrolling containers or candidate transactions; Otter still owns the command IDs, menu snapshots, modality, and selection.
The same UI-thread projection updates the port and group painters, progress notices and AI editors in place. Port anchors attach outside the pin edge; theme changes do not alter clipping, hit regions, or the image. The picker and decision dialogs retain Win32 ownership, capture exclusion and native text editing. The tray, favorites, layer and Live menus keep their existing snapshot and cascade behavior; only their drawing consumes the resolved palette.

## 1. Runtime boundaries

Manual mosaics default to **Pixelate**, a visual effect rather than a privacy guarantee. Preview and export compute the same document-aligned PBGRA cell means on the current working image. Cells intersecting protected bounds use the source-free privacy grid instead. When the lower raster cannot be isolated safely, the whole effect uses that grid. Solid redaction remains independent, and sensitive-review mosaics always start in privacy mode. New sessions distinguish brush and rectangle variants of `pixelate` and `mosaic` explicitly.

The desktop keeps pin activation, inline key cues, crop dimensions and capture labels outside the exported document. Crop dimensions use the clamped preview operation even when there is no room for a thumbnail. Desktop icon restoration retains ownership across bounded retries; Art discovery refreshes the open dialog rather than replacing its selection with an unseen catalog.

- Static and Live pins use the same `otter-media::pin_edge_window` controller
  with independent state, timer IDs and an `otter-core` tracker per drag.
  The host applies returned positions after releasing controller borrows. Static
  pins also check the tool panel; Live suspends input before retracting.
  A fast cursor impact is remembered through pauses, but only bypasses the ordinary size
  thresholds if the pin still crosses that monitor edge on release. Cancellation discards it.
  For ordinary drags, a scrolling capture can dock only when the visible span is strictly
  below 10% of the physical monitor's width (left/right) or height (top/bottom). Quick
  Access promotion preserves the capture kind; aspect ratio is not a proxy. The pill
  centers on the visible span and fits inside the work area at the current DPI.
- `otter-media::pin_wheel_window` coalesces at most 256 packets per dispatch,
  including the initial packet. Zoom may process its own geometry acknowledgements;
  opacity keeps them queued and clamps each delta in order. The host still owns
  proxy lifetime, normal/minified opacity, preview handoff and rendering.
- Quick Access (Scheme A multi-card stack) presents captured screenshots in non-activating,
  topmost, capture-excluded (`WDA_EXCLUDEFROMCAPTURE`) layered HWNDs anchored to the monitor
  work area alongside a same-spot bidirectional ear handle. In ordinary selection, `Q` toggles
  between pin and card without committing; release commits the current action. Unlocked cards
  share an idle countdown paused by hover, drag or OCR. Folding keeps locked cards visible and
  preserves all items. Copy/save receipts belong to the source card. Capture overlays suspend and hide
  all Quick Access HWNDs via `CaptureSuspendGuard`. The four corner stacks are joined by an optional
  top-centered horizontal row (one to five slots). A 140 ms ear dwell expands the shelf without
  activation unless disabled or suppressed by fullscreen policy. Clicking the folded or hovered
  handle locks the shelf open and shows a padlock; clicking the padlock unlocks and folds it.
  This is separate from locking an individual card. Capture-only expansion retains one-click dismissal.
  Direct captures enter `Ctrl+H` immediately; deletion and FIFO eviction archive them in the Recycle Bin.
  Optional `mirrorCaptures` (off by default) adds a session-only reference after ordinary pin display
  or successful copy, outside forced redaction. This neither records history nor recycles the source.
  Locked cards survive mirror admission; folded previews defer thumbnails and QR until shown.
- Desktop icons are left alone by default. Capture-time hiding is independent of the manual tray toggle.
  The selected static pin uses the same accent with its tools open or closed, including move/zoom frames.
  Inactive tool strips remain opaque. Delete closes an idle pin like Esc without taking priority over
  annotation deletion. Closing the last pin via the recycle menu keeps its replacement host hidden.
  Rapid local reversals on either axis of a single-pin drag toggle the temporary hiding of other pins.
- Static pin layers are local documents. A bounded ordered stack owns raster planes in source coordinates;
  Canvas and export paint visible raster planes and annotations in the same tree preorder, with
  each parent behind its children and the last sibling on top. Flat pins keep the composite fast path.
  Drag previews use private candidates outside document history and export. A paired undo requires matching history cursors in both
  documents. A detached child is retired on undo and recreated on redo. Session files store editable
  resources separately from ordinary exports; do not share the session directory as a redacted image.
  Selection copies retain editable planes and remapped vector parents only in process; the public
  clipboard receives a flattened selection. A session-only acyclic source link updates one target
  plane from the committed display, retaining target placement and opacity without adding undo steps.
  Closing the source leaves its last committed pixels. Explicit unlink instead remaps the latest
  editable source subtree at the link's position, inheriting its offset and opacity but not locks.
  The mask dialog can retain one preview backdrop up to 8 MiB. It maps new gesture points
  incrementally, clipping the complete GDI path to preserve joins and lasso closure.
  This display cache never replaces source geometry or changes exported pixels.
- The [image editing flow](../development/AI_LAYERED_PINS_PLAN.zh-CN.md) and [spatial AI control semantics](../development/AI_SPATIAL_FLOW_AND_CONTROL_SEMANTICS.zh-CN.md) are optional. Only selected
  committed displays (separated into a redacted clean base and an optional annotated locator guide when control overlays are present), a hard mask when applicable and the reviewed instruction enter a local Loom task.
  Loom authorizes image operations separately from chat. The selected gateway may forward them online.
  Previews do not enter the document until acceptance; precise edits restore all unselected pixels locally, and approved control annotations are retired in the same undoable transaction.

- The freeze command captures one SDR desktop frame before selection. Retake uses only in-memory geometry on the current monitor layout, never a path or restored session. Its second sample goes directly to the comparison viewer, not to the two-input heat map node. Scroll recovery retries from the last trusted image without relaxing alignment.
- Loom supplies a per-device pin interaction policy. A missing local legacy preference means off. Interactive AI path, context bundle, MCP push and one-time snapshot commands use the current composite without a review dialog. Masking is an independent undoable edit. Edits invalidate OCR evidence. Private bundles omit optional metadata and OCR; private snapshots omit the text payload. Spatial AI displays the mask reminder next to Send, not in a second dialog. This is not a system-wide output filter.
- Local Live alerts sample new frames only, with bounded staging and no remote subscription. One-time device snapshots reuse authenticated PNG delivery. A confirmed text card can include a bounded UTF-8 payload inside that PNG; the receiver never writes it automatically, and snapshot sessions cannot become continuous updates.

- Pixel-view and scaled-export policy lives in `otter-core`, without HWNDs,
  codecs or publication authority. Desktop presentation samples only the base
  with nearest-neighbor when physically enlarged; grid precedes vector annotations.
  Hover reads submitted redacted pixels and never enters ordinary snapshots.
  Explicit scaled output clips and resamples the base before target-density vector
  painting, then applies framing/watermarks. The modal defaults to original size;
  scaled copy reuses the existing cancellable copy worker and publication boundary.

- The language catalogs ship inside the binary. Independent literal labels in both languages share a read-only index; messages with variables, references or missing translations retain Fluent resolution and English fallback. The application does not open translation files at startup.

- Secondary dialogs retain native HWND focus, editing and IME behind shared Graphite
  field frames and segment tracks. Seven preference pages share a fixed frame. Shortcut,
  interaction and naming viewports scroll internally; hit regions, tab order and EDIT
  placement follow the same geometry. Fullscreen DND stays in General. All three quick
  access settings are in Interactions. The outer loop owns popup dispatch; monitor changes
  retire the active dropdown and rebind native edit fonts before the old fonts are released.
  Confirming beautify or watermark details edits the parent draft. Only Apply writes that
  draft. Storage actions instead run immediately and independently of Apply/Cancel.
  Release checks and staging return through a window-owned receiver. Download progress
  counts payload bytes; a missing total never yields an invented percentage. Closing the
  window cancels further socket I/O, including proxy and TLS handshakes.
  Only confirmed exit starts replacement; a failed launch restores the previous
  executable and hook or retains recovery copies. Local OCR binds text to
  a display revision and retains only geometry for snapping across annotation changes.

- A confirmed two-pin comparison resolves the compiled-in `otter.bundled.pixel-compare.v1` Art definition. Its `before` and `after` inputs are flattened independently, and only its committed `output_image` heat map is paired with `before` in a protected comparison window. The separate A/B Art preview shows its divider within the result pin, not in that window.

- The whiteboard Live **candidate** has only a memory receiver. It binds an explicit short-lived physical selection to the direct publication's source lease, session/epoch, sole viewer, board generation and editor revision. A mask decision for every pixel must belong to the same selected frame; it is applied before drawing and again before delivery. Missing/changed observations retire the candidate. Membership in `viewerDevices` is not proof of a connected receiver. No capture producer, raw/H264 transport, or remote input capability is connected here.

- Region Live independently binds its physical target before starting WGC. A newly copied texture can carry its binding generation and original WGC timestamp; a repaint cannot advance either. This is not a redacted frame. Whole-monitor and window capture do not produce that region evidence.
  Only a monitor crop with continuous, unambiguous `ReportOnly` hints wholly outside its
  bounds can defer a copy. Hold at most one actual frame for at most 100 ms before
  revalidation, without extending the deadline. The first intersecting or uncertain
  update bypasses the hold; cancellation drops the pending frame.
- `MonitorPicker::begin` installs a same-thread top-level HWND observer and registers monitor-interface device notifications before returning a choice. The prepare-only WGC adapter matches the monitor to a unique active DisplayConfig target, adapter/source/target IDs, rotation, physical bounds and DPI at confirmation, around item/session creation and around texture copying. An observed disruption, owner exit or item closure permanently invalidates that choice. The reader owns the item and frame pool together; it has no capture-start, export or publish API. Matching snapshots cannot prove that a transient unplug/reconnect notification has already reached the window thread at the instant a frame is copied. Whole-monitor board preview and sharing therefore remain disabled.

- An idle region Live window has a **local-only** board command. Its protected sheet keeps one rectangular redaction separate from annotation history. `M` starts a replacement, dragging defines it, Enter confirms that unmarked pixels remain visible, and `X` revokes it. The sheet uses the physical source region (minimum 640×128); its two toolbar rows are not drawable. Only after confirmation, a weak observer samples the existing stream at most ten times per second for readback. A worker accepts newer same-selection tiles, overlays the confirmed ink between opaque overwrites and returns a small local preview (upper left). Revocation disconnects pending replies; source closure or selection replacement ends the sheet when observed. The sheet never starts capture, encodes, or publishes; ordinary Live presentation has an independent cursor.

- The structured OCR reader consumes declared table/formula attachments for the current static pin. Its protected cell preview and local export never invoke recognition. Separately, an explicit Word or LaTeX copy can request `neuro.official/ocr-structured` through the authorized command bridge. Ordinary text and Ctrl+C remain local. Only the selected crop (six pixels of padding) and relative row geometry leave the pin for this command. The worker reconstructs prose and formulas from glyph coverage in reading order; the UI rechecks source, lifetime and clipboard sequence before publication. A recognition failure can fall back to the original selection, never a late clipboard overwrite.

- Only an explicit whole-pin formula scan can install a formula result. Its declared `neuro.official/ocr-structured.formulas.v1` boxes can supply transparent, atomic selection nodes where local OCR found no words. Models and ONNX Runtime belong to the optional independent capability, not the pin or idle OCR scheduler.
- Local OCR can retry a missed highlighted strip and group inline expressions and stacked fractions into atomic selection targets. A bounded ink scan can also recover a standalone printed equation missed by Windows. It requires two operands and a relation, local font matches and agreement with legible overlapping words. Rows without OCR anchors are selection-only. Ambiguous runs keep their text. Neither path rewrites the OCR transcript or installs a model result.
- A text press activates its pin before capture. Dragging across an unmodified click-opened OCR row returns the gesture to the pin selection and its menu, without taking over an edited draft or an IME composition. Selection follows visual row order in both directions. An edited row is reprojected at its committed metrics; only complete, unchanged formula groups on the same unmasked source may survive.
- Word and LaTeX copy measure cached formula coverage over the union of selected spans, excluding gaps and duplicates. Adjacent expressions are emitted once in visual order. A partial cache cannot suppress recognition of unmatched formula runs when an authorized model is available. Offline, unmatched runs stay as text; local conversion supports common notation and falls back to plain text with a notice.
- For a single equation, Word copy offers standalone MathML, HTML and delimiter-free LaTeX as plain text. In Word for the web, choose **Insert → Equation**, paste in the equation pane, check the preview and choose **Insert on page**. Pasting into the document body can flatten the math. Copy one equation at a time for this workflow; mixed selections and the LaTeX command retain math delimiters.
- To verify editability, close the pane, select the inserted equation and reopen **Insert → Equation**. Edit a subscript in the loaded structure and choose **Insert on page** with the original still selected. Check that the same line changed without duplication and that copying it back from Word retains OfficeMath fraction, radical and script nodes, not just formatted text.

- Static pin translation checks the original OCR attachment binding before showing
  local inpainting or a frosted fallback. Inline edits live in a separate
  source-revision/digest-bound workspace record, never in the attachments.
  Large initial bakes run on a cancellable, budgeted worker; flat output waits
  for the bound result. Mode changes keep the last committed display until the
  new backdrop and glyphs can be committed together.
  Copy and export replay the replacement backdrop and DirectWrite text below
  annotations. Only mode and original/translation icons live in the secondary
  strip outside the pin. In the edit strip's Select mode (`Ctrl+E`), hover over
  a block for an outline or double-click it to open the native IME editor.
  Outside edit mode the translation remains visible without the hover outline.
  Hold `F8` for a temporary peek; `Tab` still opens the parameter panel.

- The capture loupe locks the physical sample at `W`/`Shift+W` independently
  of pointer-motion sampling; `Shift+C` uses the committed second sample for
  the WCAG report. The pin palette clusters the settled redacted composite
  with no fallback to hidden source pixels, including during translation peek.
  The no-activate dock routes paired mouse presses/releases; its format key
  stays with the focused source pin. Spotlight adds darkness only and never
  enters saved output. Clipboard transfer and hidden card-window staging
  recheck the source immediately before publishing a result.

- `canvas.whiteboard` opens a transparent composition surface on the owner's monitor from the tray or an explicitly assigned shortcut. Only focused client input draws a laser trail or bounded local editor vectors. Holding Shift makes just this HWND pass pointer hits through; a focused release restores it, while focus loss or a missing release closes the session. Closing drops the editor, toolbar, timer and graph. No desktop pixels enter a document or an export.
  `whiteboard_handoff` owns one bounded snapshot between board retirement and a separate selector. A board can issue it once. The selector checks its target on messages and timer ticks; the first mismatch or expiry drops the vectors even if the old geometry returns. Only a fresh confirmation for the same display, physical bounds, DPI and board generation can move them out. The 15-second budget starts before retirement; the receipt lasts at most another two seconds within that budget. In private-window tests the selector paints its own opaque geometry plane, never the desktop, and a separate Enter confirms the painted selection. Only a synthetic tile is composed. There is **no production capture command**: real display identity, destination and user confirmation across modal teardown still require platform verification. The normal live chooser primes a loupe and frozen selectors already hold a frame; neither should be substituted, nor should capture protection be changed.

- The GIF, animated WebP and APNG encoders compare already-flattened opaque frames,
  retain only the previous frame between calls, and cannot open a capture device.
  Lossless WebP rounds dirty origins to even pixels and extends stationary holds.
  APNG converts dirty rectangles row by row with bounded compression buffers.
  Finishing an encoded stream is not publication of a recording file.
  MP4 is silent by default: no audio endpoint is initialized. Explicit MP4 audio
  consent starts only the selected system loopback and/or microphone endpoints.
  Both paths mask microphone PCM on the sample timeline; system audio keeps
  full volume while the microphone is muted. Failure aborts without switching sources.
  Pause and trim share the video timeline. Direct MP4 streams PCM through a bounded, zeroized window into AAC;
  editable recordings keep a bounded private track until cancellation or export. The MP4 sink accepts a writable, seekable Media Foundation byte
  stream and pads odd physical dimensions without sampling outside the input.
  Wave 3 Auto-Zoom demo mode (`record_pointer_log`, `record_cursor_smooth`, `record_auto_zoom`,
  `record_video_beautify`) stores bounded pointer samples and clicks relative to the sampled
  viewport, plus pan intervals in active time, on the private recording stage. Automatic zoom
  targets stationary clicks without chasing a moving follow camera; manual zoom remains editable.
  Demo mode hides the OS hardware cursor via WGC
  when available (`cursor_hidden`), defers webcam PiP to a delete-on-close overlay track for
  foreground auto-scaling, and single-bakes the beautify backdrop + rounded-corner alpha mask once
  per export. Panoramic `Ctrl+3` long capture (`long_capture_sticky`, `long_capture_panoramic`,
  `long_capture_panoramic_search`, `long_capture_panoramic_compose`, `long_capture_panoramic_session`)
  detects translucent/blinking sticky bands (`+4 px` margin), floating buttons and large panels.
  Registration excludes screen-stationary patches at both ends of a translation; only weak votes
  require the quarter-scale pyramids. Full-resolution verification staggers both sample
  coordinates to avoid repeatedly sampling whitespace between text rows. In Auto, a run
  of exact same-axis translations can drop redundant intermediate frames only where the
  endpoints cover them without masks. Retained pixels and accepted frames have separate
  limits. Full-resolution verification and local
  anchor loop-closure precede 3 finish crop modes (`MaxCompleteRect`, `FullEnvelopeTransparent`,
  `FullEnvelopeBackgroundFill`). Finished captures go straight through W3-1's post-capture
  Pin / Quick Access preference. `long_capture_recording_session` holds the sidecar outside the
  region picker's modal lifetime. A generation check invalidates reads spanning another selection;
  the host delivers once after the panel closes, even if the initiating pin has since closed.
  `long_capture_sidecar_zoom` expands the preview from fit to 1:1 without changing the selection.
  `long_capture_preview_zoom` maps the visible slice of a large document; `long_capture_detail`
  samples that slice from accepted frames, separate from the full coverage grid and export.
  The sidecar starts on one axis with sticky filtering on. Only a verified turn enables
  free motion. Frame and Crop share the top-anchored zoom strip and canvas. The front
  HWND covers the header plus the viewport or the crop grab area (long_capture_sidecar_region).
  Manual edges stay in mosaic coordinates. The trim input uses a bounded pixel index per
  preview; matching is optional. Preview, telemetry and raster apply the same four anchors.
  `long_capture_navigation` shares the minimap projection for hit testing and painting. Only
  explicit viewport drags and arrow clicks queue navigation steps. Each step tries one wheel,
  including turns in Auto. A delayed read verifies an unchanged view or uncertain delivery
  before a physical pan inside the bound window. Only accepted page movement changes the lock. The worker
  revalidates the target and overlap before advancing the outline and the displayed viewport.
  Fixed rails alone cannot veto a requested scroll along a nearly full-height article
  (or its horizontal equivalent). A confirmed step within the displayed map updates the
  viewport and hit region together, without waiting for the next thumbnail or moving the crop.
  Dragging or using navigation and toolbar buttons pins both sidecar windows in screen
  coordinates until a display change or session end, including asynchronous preview updates.
  A turn requires more travel than the initial grab and discards pending momentum and fallback,
  not an already delivered wheel. Explicit navigation constrains matching, loop closure and
  physical fallback to the requested axis even on a 2D branch. An unmatched repaint gets one
  same-axis observation without wheel replay or permission to pan. Passive 2D matching stays free.
  Recording navigation sends the wheel to the original selection hit, even after a crop pan
  has left that point behind. The worker rechecks the hit and the current crop before delivery;
  moving onto a non-scrolling rail must not retarget input. The original visible frame and any enclosing child bound
  both the candidate and the accepted capture, including the final shortened step.
  `long_capture_sticky_floating` compares screen and document coordinates within one physical
  view. Large panels use provisional pair masks and real backfill only. Small controls and flat
  fills require three frames. The minimap and export share frame-local masks, not registration.
  Finish drains bounded tail samples and composes trusted frames without a second confirmation.
  `long_capture_sticky_rail` compares thumb movement with registered vertical motion and limits
  repair to flat gutters. Unobscured samples take priority over the inferred background.
  `long_capture_browser_rail` separates the moving scrollbar thumb and fixed stacks of
  corner buttons from the list. Gutter selection checks for text beyond the separator
  rather than choosing an empty outer margin. `long_capture_panoramic_retention` checks
  output headroom before committing a sample. It compacts straight runs within one
  physical view, retaining turns, dock sources, the newest three samples, and strips
  visible only between obstructions. Floating masks store fixed-pixel evidence rather
  than indices into discarded samples. The user-visible count still tracks accepted frames.
  When merging two byte-exact steps in an unmasked 1D run, retaining 35% overlap suffices;
  other merges still need 50%. `long_capture_minimap` projects frame spans onto preview
  rows once per render and samples complete unmasked rows directly from contiguous runs.
  `long_capture_raster` skips background sampling only when unmasked frame coverage
  spans the entire envelope. Both preview and export let later exposed document pixels replace
  provisional backgrounds at masked list markers.
  Preview estimates observed coverage on a document grid (long edge at most 220 samples).
  An opaque fallback, intentionally suppressed rail/list and unseen corner are not observations.
  Only a provisional sample in the current viewport accelerates passive polling; a matching
  frame count is required to shorten a physical step. Neither action sends another wheel.
  `long_capture_carousel` checks for a local repaint in world coordinates. Textured
  witnesses outside the repaint must support the page translation; a stationary sidebar
  alone cannot prove a still page. An existing animation footprint can disqualify a
  competing ticker-only offset. Within one physical view, `long_capture_carousel_margins`
  can resolve a rejected axial step using matching boundaries on both sides of the repaint.
  `long_capture_carousel_tail` checks distinct scrolling text beyond the measured repaint,
  not the padded registration guard, to distinguish a pause from another scroll.
  `long_capture_exposure` retains source indices and bounds,
  not extra bitmaps. With filtering enabled, preview and export reuse the same selected
  exposure after applying the current toolbar and dock layout, without claiming coverage.
  `long_capture_consensus` runs only for an axis-constrained `NoOverlap` within one physical
  view. Moving textures must agree in at least ten of sixteen blocks across all quadrants,
  with no competing eight-block peak. Independent A-to-C registration must match AB + BC.
  Consensus alone cannot rescue ambiguous pairs. `long_capture_seam` can move an unmasked monotone
  axial cut by up to 24 pixels to avoid blending repainted strokes. Two quiet lines and
  a full-width residual check are required; the usual four-pixel feather is the fallback.
  `long_capture_archive` keeps the newest four retained frames contiguous. Older views
  use world-aligned 16-row strips for vertical Auto or 96×32 tiles otherwise. Only identical
  bytes at the same coordinates share storage, looking back at most sixteen grids. A failed
  conversion leaves the frame intact. Revisit alignment may unpack one anchor at a time.
  The limits on accepted frames, logical input pixels, output dimensions and shared leases
  still apply. There is no disk cache of source frames.
  `long_capture_raster` shares layout, crop, masks and seams between ordinary composition
  and PNG scanlines. Bitmap composition counts missing source pixels before fallback.
  Streaming uses up to 128 body rows (4 MiB target) plus four lookahead rows per side;
  background fill samples the global perimeter. All finish gestures send the current trim in the
  compose command after draining pending observations. No file picker interrupts capture.
  `long_capture_sticky_chrome` checks fixed edges against document motion, including sparse
  toolbar outlines. Preview and export keep the outer bars intact and prefer exposed body
  rows over internal bars and shadows when filling gaps. Across physical crop steps,
  `PanChrome` checks the shared part of each scanline against the last confirmed
  toolbar. Matching fragments cannot fill body gaps; the original frame is still
  available as a fallback. This does not seed registration in the next viewport.
  `long_capture_sticky_sidebar`
  looks for the column gap below the detected toolbar, then measures a list's shift at
  docking or release independently of the article. A verified
  anchor selects one intact list within the same physical view, even if some text baselines
  changed while scrolling. `long_capture_sidebar_motion` checks that a partial shift
  has unique, distributed support before using it for newly exposed rows on the final
  step. A single crossing cannot overwrite earlier links. For an unplaced dock seen in
  multiple frames, `long_capture_sidebar_anchor` checks the upper view and, if needed, the
  closest earlier moving view for a unique prefix of matching text rows. The list may gain entries or change spacing below
  that prefix. Preview and export reuse one intact sample from the first matching
  line, leaving the toolbar above it in place. At the page bottom, the list may slide
  partly out of view. During consecutive crop pans the known displacement gives the exact
  intersection with the last confirmed dock. `long_capture_sidebar_lines` verifies disjoint
  text runs against either stationary witness, including isolated index marks; a new link
  is not masked just because the rows around it match. When too little label ink survives
  to estimate motion, `long_capture_sidebar_markers` compares isolated marks with the
  retained list and its rejoined tail. Two separate baselines must agree on one world
  offset before preview and export can mask those strokes. A one-pixel oscillation needs a
  return to the first phase across three distinct page positions. `long_capture_sidebar_tail`
  verifies consecutive physical overlaps even after the original dock has left the crop.
  It tests line spacing, indentation and marker or label ink relative to a whole line's
  left edge, so a tall trailing badge cannot stand in for its index. It reads each
  rejoined scanline from its first exposure without building another tall bitmap,
  leaving unrelated footer pixels in place. A lateral pan ends tail discovery but
  rechecks the already rejoined rows within the shared columns. A changed label
  keeps the entire line, and a new scroll ends the physical overlap chain.
  On a reverse scroll after a lateral turn, `long_capture_sidebar_revisit` freezes
  the physical offset at the turn. It compares the shared columns with the last
  stationary pair and its verified extension, never with the newly detected
  dock itself. Only matching text runs are suppressed, not the whole strip. When the
  remaining overlap is byte-identical, no further floating-panel scan is needed for that pair.
  The recording worker gates pixel acquisition by active time before calling
  the producer. Its lossless preview uses an exclusive, quota-limited disk
  stream deleted by Windows on final handle close, including process exit.
  The region recorder starts sampling only after an explicit Start in the
  protected control strip. The same strip keeps live commands in place while the output and
  frame-rate controls switch to elapsed time and size. A drag grants a fixed physical region
  unless the user opts into cursor following within that monitor;
  a double-click binds one WGC window item and never falls back to monitor pixels.
  Window minimization, disappearance or unreadable capture protection fails closed.
  Window frames fit the original encoding canvas after DPI/size changes.
  In editable mode the studio places a playback-only seek bar directly below the preview. It seeks within the trim span without changing the aligned speed and zoom tracks under the toolbar. Camera, background and output settings share the right rail. Smart idle speed-up
  fills only unedited intervals; clearing speeds preserves cuts, trim and zoom. Save and Copy or
  Save As delivers H.264 MP4 with optional audio, or silent GIF, animated WebP or APNG.
  Transcoding reads only the sealed lossless recording. The MP4 writer seeks
  within the same exclusive staging handle and may not grow it past quota.
  The recording export stage is created with delete-on-close. Publication adds
  a no-replace hard link to the completed file in the very same directory;
  process exit drops the temporary name without scanning user folders. An
  unsupported filesystem fails closed; this is not a power-loss guarantee.
  Optional local action hints are confined to the excluded recording strip.
  A confirmed Start/Resume activation pulses a fixed label after frame admission;
  the hint is not a record of a keystroke and never enters the movie or Live.

- Expanding a cropped canvas preserves the visible portion of crossing annotations
  and their editable geometry, without revealing paint clipped by the previous
  frame. Older versions cannot open sessions containing the `otter-clipped`
  vector type; unclipped annotations retain their existing representation.

- Pixel comparison freezes settled display snapshots on confirmation, including
  the effect node’s own overlays. The protected modeless observer retains flattened
  pixels independently of both source HWNDs; no Loom execution or clipboard is involved.

- Edit controls route selected vector properties through annotation history rather
  than overwriting creation defaults. The pin sidebar keeps one outer frame across
  three pages. Its inbound flow switch can restrict a local return path but never
  expands the remote sender's grant. Layer footer and keyboard actions use the
  existing deferred command owner, outside the clipped tree.

- Each document owns a modeless export panel. The keyboard router tracks each
  panel separately without disabling pins or registering a global modal flag. The
  main pump publishes screenshot pins without closing other drafts, and validates
  a committed pin export against the original display stamp after the callback returns.
  Manual export applies optional DirectWrite glyph outlines to the flattened,
  decorated WIC bitmap. A draft shares one clock sample across watermark preview
  and encoding. The residual lens measures and blind-decodes bounded preview
  pixels off the UI thread; its PSNR and CRC result do not predict the final
  encoded artifact. The parameter column scrolls independently of the frame and
  preview. The shared watermark sheet separates this-export edits from explicit
  default publication, which checks the original policy before writing. Saving
  an image alone never changes defaults. Single-file overwrite requires opt-in,
  locks the original and stages the replacement before moving the old file to a
  recovery name. A competing destination is never overwritten; recovery can leave
  the original under that name. Multi-page output remains create-only.

- Explicit pin copy prepares flattened formats off the UI thread. If another
  window briefly holds the clipboard before transfer, the same request may
  resume on its timer. It must still own the document and clipboard sequence.
  Partial transfers are never replayed; only a post-close receipt binds the
  in-process editable cache.

- Animated GIF, WebP and APNG pins decode on bounded workers. A disk source
  keeps a read-only lease on the selected file identity and never allocates a
  whole-file byte buffer. In-memory clipboard input retains its encoded budget.
  Small animations keep a direct table. Larger disk animations open after
  indexing and decoding the first frame; replay advances a rolling post-disposal
  checkpoint and adds sparse checkpoints as it visits frames. A cold seek to
  dependent frames can still need to decode from an earlier checkpoint or the
  start. Codec scratch, checkpoints, live display clones and returned windows
  share the 64 MiB decoded-raster budget. Original-file copy and drag stage
  verified stream copies under the clipboard disk-cache policy.
  WebP lossless admission currently requires one main Huffman group and
  constant transform subimages (also for compressed alpha). Other valid
  lossless encodings are rejected before the codec: its metadata limit is not
  a bound on arbitrary Huffman allocations. This is a compatibility restriction,
  not full WebP coverage or a total-process RSS claim.
  Frame advancement replaces the editor's source without
  changing its undo cursor; destructive edits retire the player. The
  playback controls belong to presentation, not any output snapshot.
  An unedited, playing pin can attach the original file to copy and drag;
  paused or edited pins export a still. Pending original-file copy and drag
  recheck this authorization before publication.

- The hover ruler reads one horizontal and one vertical strip of the confirmed local pin presentation. It retains scalar distances only, never an original raster, and draws its HUD outside the magnifier's lower pass.
- Manual [pin rulers](../features/PIN_RULERS.md) retain a bounded per-pin list of source-coordinate lines/angles, independently of hover sampling. Their shared vector recipe enters detached image/Art snapshots only after explicit export opt-in; clipboard/source documents and ordinary auxiliary display remain separate.
- Review stamps reuse editable serial-badge geometry, text and paint. Their
  creation transactions add an annotation without advancing the number counter.

- Stitching captures the selected pins' committed displays. The existing
  import and export workers share a compositor that applies annotations and masks
  before layout. They publish either a flat pin or an exclusively created PNG,
  without editable source layers or capture provenance.
  Paged export accepts the settled lossless PNG, not the editable source. The core
  scores adjacent scanlines; the host stages and commits each page separately.

- Ordinary region capture gets element bounds from a separate ordinary-token,
  Job-limited UI Automation worker. The selector never waits for COM or child
  termination. It retains the cached window hit on denial or a missed 40 ms
  request deadline; the geometry pipe carries no text or image data.

- Both region selectors share core's physical-pixel gesture model and media's
  Win32 modifier sampling and bounded Z-order snapshot. Media's `capture_frozen`
  handles quick release, adjustable confirmation and Live window intent on the
  owning thread. The host retains HWND lifetime, the message loop, painting,
  loupe, clipboard and the separate realtime/boolean controller. Window tests
  in media use their own HWNDs; the product selector still has host tests.

- Pin position locks are workspace state, not group permissions. The canvas
  draws their marks as window chrome. History and favorites search use their
  existing metadata indices without opening images or asking Loom to run OCR.

- **Privilege:** Windows selects the desktop token at launch. The same workspace lock
  applies to ordinary and manually elevated sessions; Otter never hands off the lock
  or schedules elevation. Loom discovery, device authorization and projection remain
  ordinary-session features. Compute workers verify their ordinary token independently.
  See [administrator capture](../features/DESKTOP_CAPTURE_EDIT_EXPORT.md#administrator-capture).

- **Capture and editing:** The desktop message pump owns windows, input and publication of
  worker results. Capture, decode, raster edits and output run under bounded worker budgets.
  Closing a document revokes late publication and transfers outstanding work to application
  retirement owners; it does not block the UI waiting for threads. Already admitted file exports
  may finish under their separate output budget. Drawing caches belong to the window or operation,
  not a global cross-window resource pool.
  Printing and MCP output slots belong to each pin. Modal timers reap stale tasks;
  completion wakes the application after the modal closes. Closing a pin or replacing
  the workspace transfers unfinished slots to output retirement without retaining HWNDs.
  Ordinary canvases use shared D3D11 devices with window-private surfaces; Tile
  retains D3D12-first selection. Hardware fallback still requires confirmed retirement.
  Capture history keeps compact encodings in save snapshots. Its single worker decodes
  panel previews, which are discarded when the panel closes.
  Manual PNG/JPEG/WebP export shares one immutable display composite. Preview encoders
  post no window messages and write no files. A cancelled preview retains its slot
  until its thread exits; saving reuses the confirmed bytes after checking the display stamp.
  Image archiving is separately opt-in at successful image copy or ordinary capture delivery.
  Each archive job retains the selected directory identity and publishes from
  its exclusive temporary file handle. It does not change workspace or settings autosave.
  A magnifier samples only the lower layers of the same draw transaction; the
  compatible bitmap and its lease are held through the output frame's `EndDraw`.
  The core solid-mask rasterizer emits device-pixel spans. WIC export and desktop
  drawing both replace partially covered edge pixels before the magnifier samples.
  Editable copies are sequence-bound in-process; public bitmap formats use the composite.
  Spotlight holes share one union mask, not one darkening operation per hole.
  Fixed-width text boxes shape glyphs in document units before zoom is applied.
  The draft view uses this annotation layout for drawing and hit testing; the
  underlying native EDIT still owns clipboard, composition, text and undo. A
  visual soft wrap never inserts a character or changes the workspace history.
  Inline translation uses the same source-coordinate layout before and after
  commit, without caret-driven scrolling. Ordinary drawing above a static
  OCR source does not invalidate its attached result.
  One-way projection keeps the receiving pin's crop and frame. When a resolved
  source has privacy effects, its pixels are composed on a worker first;
  outside a redacted source crop the supplied grid is transparent, not original pixels.
  Input-transparent pins retain an independent tray recovery path. Neither this
  feature nor shortcut management uses the Live hover hook.
  An idle parked pin may reuse the window manager's submitted bitmap only on
  an unchanged ordinary paint. The preview keeps a weak storage identity and
  presentation evidence, not a second software bitmap. Uncertain geometry,
  redaction, display or overlay state forces normal refresh.
- **Live:** Windows Graphics Capture owns acquisition; source input has a separate
  permission and lifetime. The co-built `otter_live_hover_hook.dll` is delivered
  next to the EXE. [Live capture](../features/LIVE_CAPTURE.md) documents the limits.
  Its package/ABI export is checked before hooks are installed, not before
  Windows loads the library. It detects mixed builds, not malicious replacements.
  A Surface viewer may reconcile an already-released lease after media loss
  only by authenticated readback with unchanged membership and actor cursors.
  It never replays input or automatically requests fresh control.
  Source recovery and emergency shutdown use separately owned processes. Remote media,
  control authorization and input release follow the [LiveRelay contract](../features/LIVE_SCREENSHOT_PROTOCOL.md).
- **Loom:** The authenticated Device connection owns the lease, directory and
  protected network requests. Local capabilities use the local bridge. Sharing,
  projected edits and Live control have separate message contracts; see
  [connection](../features/LOOM_CONNECTION.md) and [projection](../features/QR_PROJECTION.md).
  Cancellation revokes execution or catalog authority before thread reaping. Connection
  replacement waits for the previous disconnect; it cannot reuse a stale lease or task result.
  Built-in shortcut configuration is a targeted request: Otter validates the revision,
  applies local registration and publishes the settings before acknowledging success.
  Hook/Art shortcuts remain independently owned.
- **[Managed Orch compute](../features/LOOM_CONNECTION.md#managed-orch-compute):** On a remote
  Windows x64 computer, Otter needs a signed Device lease, a matching local grant and
  per-device enablement by Loom. The Loom computer uses Loom's own executor instead.
  Loom owns the Hub connection, credentials and package source. Otter verifies the
  publisher independently and runs the node as the desktop user over private pipes
  in a Windows Job. This is neither an Art worker nor a sandbox for project code.
  The desktop owner stops the worker on disconnect, scope change, revocation or exit;
  package transfer and process supervision stay off the UI thread.
  The ignored `joint_paired_loom` test exercises persisted Device pairing and revocable
  projects-only consent in a disposable profile. The separate `joint_ephemeral_loom`
  test requires `OTTER_JOINT_DISPOSABLE_PROJECT` to select its sole `projects/build`
  directory and holds the Device key and grant only in memory. Both require real
  Loom approval and a connected worker; neither is a desktop UI test or fallback.
  `joint_desktop_loom` instead drives the desktop owner on a private Win32 desktop.
  It substitutes a fixed disposable folder and confirmation under `cfg(test)` only;
  normal persistence, reconnect, revocation and shutdown remain in the application.
- **Art surfaces:** Otter renders validated native scenes. Scripted surfaces run
  inside a restricted QuickJS process with CPU/memory limits and no browser DOM. Approved
  `Surface` operations and resource admission remain distinct from Loom execution.
  Shared compute workers are checked while suspended for the expected user,
  session, integrity level and lack of elevation/UIAccess before any payload runs.
  Short-lived image workers are scoped to the resource origin; HLSL workers are
  scoped to the target and current selection identity. Idle workers retain their
  Job limits, yield capacity to queued work and are reaped by the parent.
  SVG font admission remains per request even when its worker is reused. See the
  [Surface and Shader contract](../development/SURFACE.md) for supported host operations.
- **Persistence:** Native profiles keep workspace snapshots and recovery records.
  Publishing received images requires workspace save; state changes retire stale
  worker results. Restore and append validate workspace contents and projection associations
  before publishing windows.
  The standalone login-startup diagnostic reads the current user's Run entry and
  legacy and component Task Scheduler records; it cannot register or launch a task.
  The restart checkpoint verifier acquires the existing profile lock and binds
  hidden restore to the exact digest and revision of the checkpoint. This
  proves data continuity, not the identity or privilege of a replacement process.
  A workspace swap cancels and retires old workflow workers in one application slot;
  their completion cannot publish an archive or receipt to the next workspace.
  Peer-version policy does not change workspace format handling.
- **Pin sidebar:** The host keeps one mini-ui property panel for Common and Layers.
  Switching tabs changes the selected indicator and viewport siblings in one redraw
  transaction. The Layers view reuses the established shell without projecting hidden
  settings; returning to Common synchronizes the current settings before presentation.
- **Display language:** Embedded Fluent catalogs are presentation resources, not executable
  capabilities. The Application owner serializes local tray and authenticated Loom requests
  through the existing settings transaction. Language publication follows successful persistence;
  changing presentation must not replace document state, editor drafts or business stamps.
  See [display language](../features/DISPLAY_LANGUAGE.md) for defaults and remote request semantics.
- **Wave 3 Offline Inpainting, Simplify & Tutorial Capture:** `otter-core::magic_inpaint`
  (`magic_inpaint_bands` directly fills opaque Auto rectangles with matching
  border profiles, preserving supported grid crossings. For scaled or compressed
  forms, `magic_inpaint_paper` validates a common background on all four sides
  and continues thin rules only when both ends agree within a bounded tolerance.
  For tight single-character edits, `magic_inpaint_glyph` estimates the paper
  above the character and checks below it for clear space and underlines;
  neighboring strokes do not supply the fill color.
  `magic_inpaint_neighbor` checks the actual mask against the strokes of a
  short line on uniform paper. It excludes lightly grazed end characters only
  when another character is substantially covered, before either repair path.
  `magic_inpaint_brush` samples unmasked paper on all four sides and requires
  long matching runs on opposite edges to continue a divider, so isolated
  letter strokes cannot seed bright streaks on a solid background.
  Desktop `inpaint_gesture` keeps hover in client coordinates and samples the
  captured brush in image coordinates, including excursions outside the image.
  `annotation_inpaint` clips the round sweep and paints it once in the upper
  pass; hover and selection feedback never enter undo or exported pixels.
  A saved, default-off switch on the eraser strip opens a blank inline draft
  after a successful rectangle or brush repair, not on replay or undo. The last
  queued gesture owns the draft. `editor_inpaint_refill` compares repaired pixels
  with the source for ink and baseline estimates. When multiple full-width
  cells agree, `editor_refill_grid` uses their spacing and stroke weight to
  position even a short glyph on the original line. Without a usable hint the
  draft starts at the top left. Confirming adds a separate undoable text
  annotation, without OCR or changing the saved text tool profile.
  The separate Text → Match text style action samples an existing label or
  a bounded region of the committed image. `text_style_sample` applies the
  resulting font and ink only to creation defaults. `editor_text_sample`
  reuses the grid estimator without OCR, repair, or document history changes.
  Other eraser selections use
  UI gradient fitting or bounded `512×512` Telea FMM, with `magic_inpaint_edges`
  screening opposing borders before path matching and `magic_inpaint_texture` blending
  exterior tiles only on opaque Auto rectangles with two-axis detail (16–128 px per
  side). Above 96 px, sparse sampling and extra checks for smooth borders limit cost
  and prevent copying texture across quiet backgrounds. When both sides are at
  least 80 px, `magic_inpaint_crossing` can prioritize a broad dark band supported
  by exactly one opposing pair over a competing background match on large gaps.
  `magic_inpaint_guide` relaxes
  the colour field using a packed equal-distance stencil. For large slanted bands
  with two supported, uneven profiles, `magic_inpaint_relief` transfers only the
  contour offsets from the wider margin before tile blending) and `otter-core::ui_simplify`
  (4-stage simplification with `ui_simplify_containers` scanline spans and exact
  channel medians, rounded divider protection, `ui_simplify_ink` stroke recovery
  including faded text rows and terminal punctuation, `ui_simplify_shapes`
  resolving isolated portraits and icon rows before colour segmentation,
  `ui_simplify_buttons` matching capsule rims and bounded cropped decorations,
  `ui_simplify_fragments` preserving short labels beside icons, reconciling paragraph
  tiers and fading copy behind headings,
  `ui_simplify_keycaps` grouping complete shortcut faces within a column,
  `ui_simplify_tones` separating accent runs and resolving palette colours,
  `ui_simplify_rhythm` aligning marked headings and
  repeated data cells over clear paper before focus clipping, and inset SDF placeholders with
  independent full-ink erasure) back
  non-destructive `EditHistory` strokes, while `local_ocr_inline` upgrades the existing
  `translation_*` inline text-editing pipeline for standalone offline OCR without Loom.
  `translation_ocr_repair` computes large draft backdrops on a quota-bound worker.
  A temporary paper fill is visible only inside the EDIT. Enter or focus loss during
  repair waits for the exact patch; later input invalidates that pending confirmation.
  Same-mode edits reuse unchanged rows, with ordered recomposition for overlapping repairs.
  For single-line OCR patches, `translation_inline_surfaces` checks the solid fill,
  surrounding paper and interior ink before restoring an inline label beneath the text.
  A clean side gutter on flat paper keeps adjacent words out of the background fit.
  Tutorial Capture (`sop_*`) requires a fresh window or region selection for each
  session. `sop_capture_preclick` samples only that selection (persistent WGC via
  `record_tutorial_window` for a window, screen readback for an explicit region).
  The mouse-only `WH_MOUSE_LL` hook takes a bounded reference to the latest valid
  frame before forwarding button-down. Only a matching release commits it for PNG
  staging. Pause and reselection invalidate the sample and cancel its producer.
  Only manual Snap reads fresh pixels after admission.
  `sop_hit_box` reconciles `capture_hover_session` ancestry with four-sided button
  edges or label runs on frozen pixels. The recording strip snapshots Auto-mask per admission;
  the worker runs optional offline OCR and returns source-space mask rectangles. It
  counts saved steps, not queued clicks. Review owns the session directory after
  handoff and remains alive independently of pins. Its native edits and Direct2D
  controls share one DPI layout. Selected and visible previews reuse the export
  crop, serial and marker renderer. The list and preview reuse the native serial edit.
  `sop_review_transfer` imports Shell drops and observes linked pins by unit and
  step/version before closed windows are retired. Undo references versioned frames;
  detached editor snapshots allow reopening after Esc. `sop_review_layers` clips
  masks for independent pin copies. Output flattens masks before resampling.
  PNG places captions above outlined screenshots or beside targets in separated frames.
  On a committed appearance change, `modeless_theme` refreshes recording and
  review frames and their existing controls. The capture-excluded layered tutorial
  strip repaints its snapshot separately. Theme roles stop at the editor chrome:
  marker and mask ink, step pixels and export rasters remain independent.
  `sop_review_reader` displays a single worker-composed PNG raster in the editor.
  Saving reuses those pixels; pending linked edits require returning to the draft.
  Other local formats include
  Markdown with assets, self-contained HTML, or native Print/PDF via `pin_print_dialog`.
  Closing review releases workers before removing the temporary frames.

## 2. Repository layout

See the [ownership map](../development/CODE_ORGANIZATION.md) for source, resources,
protocol fixtures and test placement. Start with the [build guide](../development/WINDOWS_NATIVE_BUILD.md)
for the internal package and [release provenance](../release/release-provenance.md)
for the difference between a candidate and a public release.
