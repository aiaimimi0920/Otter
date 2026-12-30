# Capture, annotation and display export

These controls are in the internal development tree; this is not a public release or
a hardware acceptance record.

* **Delayed capture:** From More captures or the delay shortcut, choose whether to freeze before selection (default) or select a region before the timer. Click the seconds to select and replace the value (1–99), or use the wheel or arrows. Clicking another window leaves the launcher open. Tab changes mode, Enter starts, and Esc dismisses the launcher. The last started mode and seconds are remembered (initially 3 seconds). Use × to stop the countdown. Release the selection to finish the frozen shot or start the region timer. Either path creates one pin without another confirmation.
* **Direct shortcuts:** Assign the initially unbound screen, foreground window and last region actions under global capture. Screen includes the taskbar on the pointer's monitor. An unavailable window produces a notice; a missing region or changed display layout falls back to selection. Direct shots respect the normal pin / Quick Access preference. PrintScreen and F13–F24 are global-only and subject to Windows hotkey availability.

* **Local path for a CLI:** Right-click a settled static pin and choose **Copy flattened PNG path for AI**. Only the absolute path is published as text. The PNG contains the committed composite, not editable layers or OCR metadata. The latest path from each pin has a deny-write/delete lease until that pin closes or replaces it. After release, normal receipt-verified cache quota/retention applies; this is not a permanent read-only archive. No command is executed, and no network or Loom context slot is opened.

* **Pixel ruler:** Toggle it on a local static pin's editing toolbar or press `Alt+R` on the focused pin. Drag a line to measure in source-image pixels; `Esc` leaves measurement. Hover guides measure only the visible presentation and, like unfinished rulers, never enter output. Completed manual lines and angles are excluded by default. **Display and export → Allow export** includes them in explicit image exports and downstream Art image inputs, not clipboard copies, AI handoff, automatic archives or the stored source. See [pin rulers](PIN_RULERS.md#output-boundary).
* **Text and leader bubbles:** With the text tool (`X`), click to place free text or drag horizontally to size a wrapped text box. Toggle **Leader bubble**, press to place the box, and drag to the target; release fixes the leader endpoint and opens the wrapped text editor. Esc before commit discards the draft.
* **Review stamps:** Select the number tool (`N`) and click its badge control to cycle
  through ✓, ✗, !, ?, and numbering, or use its bottom-right dropdown arrow to select directly from the badge menu. Set the outline/glyph and fill
  colors as for a numbered badge. Click to stamp, or drag from its center to
  set its radius. Each stamp is one undoable vector annotation.

* **Stitch selected pins:** Ctrl-select 2–16 static pins and right-click one
  of them. Choose horizontal, vertical or grid. Each pin's committed display
  is rendered separately, including redactions. The new pin contains only
  flattened pixels. Quick commands center at original size with no gap.
  **Configure stitch** offers adaptive alignment and 0–64 px spacing. Gaps and
  uncovered areas are transparent. Choose **Export file…**, then select a new
  PNG path to save without creating a pin or replacing an existing file.

* **Quick save:** Right-click a pin to save a PNG with committed annotations. The
  beautification and watermark defaults apply independently, not the unsaved
  settings of any open export panel. Existing files are never overwritten.
* **Work while exporting:** Move or right-click the original pin or other pins,
  open an independent export draft per pin, or press `Ctrl+1` to capture another pin.
  Moving a pin does not discard its draft.
* **Split a long pin:** If either dimension exceeds 2400 px, the export panel
  offers PNG pages. Select 16:9 (landscape), A4 (portrait), or enter the desired
  page length in pixels. Otter searches near the ideal cut (up to 64 px) for a
  quiet band across the long axis. `_part01.png` onward are new files; a failure
  stops the batch and reports the completed count, last output and failed path.

* **Element snapping in ordinary region capture:** Hover before dragging. Roll the wheel
  to expand or shrink the highlighted region by one ancestor and click to accept it.
  The selector starts with the cached window rectangle. Its optional worker reads
  bounds, not control names or values; a missing or late response leaves that rectangle unchanged.

* **Lock one pin:** In browse mode press `L` or toggle the lock in its context
  menu. The workspace remembers this lock. Dragging, resizing, wheel zoom,
  edit entry and Escape dismissal are blocked; it does not enable pass-through.
  Corner lock badges are display chrome and are not exported.

* **Scrolling capture (`Ctrl+3`):** Select the viewport, then scroll or drag the source itself.
  Drag the slider below the toolbar from fit (left) to original pixels (100%, right).
  The preview follows the active area if the entire image no longer fits on the monitor.
  Zoom only changes the preview, not the captured area or the exported image.
  Start along one axis. A confirmed perpendicular step enables free turns, diagonal
  movement and retracing. Sticky filtering is automatic. Keep at least 35% overlap on
  each axis. Drag the orange viewport or click an arrow for one wheel step. The panel stays
  in place after a drag or toolbar click, even as the preview changes shape. Thin orange
  frames can be grabbed just outside their outline. Drag vertically on a horizontal branch
  to extend it at the current horizontal position. Small sideways movements do not turn
  an established vertical drag. Turning discards queued steps in the old direction. Every step tries
  scrolling first at the original selection point, even after panning past that point or
  turning across the initial axis. If the page stays still after a delayed check, the selection pans up to
  the original window or desktop edge. A continuous drag keeps the two most recent pending
  steps. Near the bottom, a large selection can take the last short section in one pan
  while retaining at least two thirds of the prior view. A timeout triggers a read, not another wheel. Failed
  alignment gets a same-axis check without another wheel or a pan. If it still fails,
  return toward the last accepted view. The sticky filter
  removes floating controls, stacked corner buttons and progress tracks on plain margins
  and keeps one copy of a docked side list when its motion can be separated from the
  article. It checks partially repainted rows separately. If only the indices remain,
  at least two must match the retained list at the same offset before removal.
  Panning farther at the bottom
  can reveal the end of a clipped list, even across several overlapping views. Matching
  rows and their badges rejoin the list rather than appearing again beside the footer.
  Large fixed panels are
  backfilled from unobscured frames; content never seen cannot be reconstructed.
  The percentage estimates how much of the full preview has real source samples, not how
  much looks opaque. `!` marks provisional areas. Scroll slowly back over the affected
  area to expose it. A suppressed duplicate panel can lower the percentage without `!`.
  The blue dashes mark the output. Press `C` to switch between Frame and Crop. Drag a corner
  or side to trim, or drag inside a trimmed rectangle to move it. A double-click on one
  side lets it follow new content again. Hold `Alt` to bypass snapping. The magnet saves
  the snap preference. Any preset resets all edges and applies the largest complete
  rectangle, transparent gaps (checkerboard), or background-filled gaps immediately.
  `Ctrl+1` temporarily suspends sampling for an ordinary screenshot. Finish with `Ctrl+3`,
  `Enter` or the check mark once. An unmatched tail is excluded after bounded resampling.
  Holding Shift does not change the Pin / Quick Access destination.
  When capture reaches capacity, finish to keep the accepted content or cancel to discard it.
  `Esc` goes to a focused pin first; otherwise it cancels a trim drag before cancelling capture.
  When slowly dragging the resulting pin off an edge, auto-hide also requires the visible
  width (left/right) or height (top/bottom) to be less than 10% of the monitor's matching dimension.
  A fast pointer impact still works as before. The reveal handle stays within the work
  area even when the pin is taller than the screen.
* **Recording limits:** Region and window recordings allow up to three minutes of active capture,
  with or without explicitly enabled system audio. Private staging and the final output are each
  capped at 5 GiB and can reach that limit earlier. The selected 15, 30 or 60 fps is an admission
  ceiling, not a guarantee of new source frames. Silent MP4 stores an unchanged interval as one
  sample with its duration instead of manufacturing duplicate images.
* **Pin an animation from disk:** Open an animated GIF, WebP or APNG from disk, or choose
  **Pin to desktop** on the animation recording's completion toast. The file stays
  read-only while the pin uses it. Its encoded size is not capped at 256 MiB;
  supported dimensions, codec features, frame count (12,000) and decoded pixel
  budget still apply. Copying or dragging the original creates a separate file
  and is subject to the temporary disk-cache quota.
* **History panel, batch drag-out, and in-place recapture:** Open **History** (`Ctrl+H`) from the pin context menu (directly below **Clipboard ▸**) or via `Ctrl+H`; choosing the menu entry brings an existing history window to the foreground instead of closing it. The history window uses a single sticky search box above an offscreen double-buffered virtual grid (collapsing the color swatch strip to zero height when empty), keeping `history.json` compact while persisting lossless full-resolution PNG originals under `history-images/` (pruned automatically on eviction or deletion). Clicking a card restores the pin at 1:1 lossless resolution and its original screen coordinates (clamped back inside active monitors if off-screen). `Ctrl`/`Shift`-select multiple screenshot cards and drag directly outside the window to drop full-resolution PNGs via `CF_HDROP` with a stacked count-badge preview (pressing `Ctrl+C` during drag copies all staged file paths to the clipboard); the same multi-file batch drag-out works when `Shift`-dragging any pin in a multi-selected group of 2–32 static desktop pins. Hover a history card with saved capture coordinates and click `[⌖]` to hide the panel and reopen the region selector prefilled at those exact pixels in adjustment mode (ready for arrow-key nudging, `Enter` commit, or `Tab` boolean precision handoff). Legacy history JSON remains readable. If a row has no original, or the PNG is missing or fails integrity validation, restore and file export fall back to that row’s thumbnail.

* **Built-in shortcuts:** Choose the authorized Otter device in Loom, edit its
  policy, and wait for the device's reply. Queued is not applied. Otter reads the
  saved policy locally on its next offline start. The master switch is separate;
  full-screen game suppression is off by default. Delay and toggle
  shortcuts have no default global binding.
* **Region selection:** Ordinary capture still commits on mouse release. `Z` toggles
  the pixel loupe; `Tab` enters boolean precision mode, and `C` copies the current colour.
  Frozen selection retains `Ctrl+C` for the selected image. In the pin colour picker,
  clicking assigns a colour instead of copying. Press `R` / `Shift+R` repeatedly
  to cycle through up to 12 deduplicated recent ordinary regions from this run
  (filtering or clipping automatically if monitor topology changed), adjust with
  arrow keys or `Tab` boolean mode, and press `Enter` to capture. The tray opens the same delay launcher as the shortcut and offers cancellation during countdown.
* **Archive:** Copy and ordinary-capture archiving are separate, initially off.
  The tray no longer exposes archive options; opening the tray cannot grant file writes.
  Pending images keep their authorized directory even if you change the destination.
  If the selected path no longer identifies that directory, the write fails;
  an existing PNG is never replaced. An unsuccessful archive does not undo
  the copy or close the new pin. Ordinary exit waits for admitted archive writes;
  an already saved workspace does not allow system logoff while an output is
  pending. Archiving is not a copy of editable workspace history.
* **Solid redaction:** Choose **Solid redaction** from the effect tool group to overwrite covered pixels, including fractional edges. Unlike an opaque-looking vector shape, the public clipboard publishes only flat pixels. Otter can paste an editable copy while the clipboard still belongs to that copy operation.
* **Copying a pin:** `Ctrl+C` queues the image; it does not wait for encoding or for another app to release the clipboard. Wait for **Pin image copied** before pasting in another window. An earlier paste can still read the previous image. This confirms a completed write, not ongoing ownership: a subsequent copy in another app takes precedence.
* **Beautified export:** Open the detailed export panel (`Ctrl+S` or **Export**). Choose an effect—starting with the first-slot **Adaptive frosted backdrop** that samples and softly diffuses the image's own colors with anti-black/anti-blowout luminance guardrails and Bayer dithering, plus preset gradients, solid/transparent frames, and custom colors—or return to Original. A preset or custom `X:Y` ratio adds outer canvas without stretching the image. The two preview buttons compare the redacted input with a thumbnail of the effect; neither changes the draft. The preview does not show exact compression artifacts or file size, and its transparency checkerboard is not exported. Confirming encodes the full-resolution image from the current draft. Saving does not remember the beautify style or change the default watermark. Manage the default watermark in Loom.
* **Region release:** Ordinary release pins immediately. Hold the left button and pause the mouse to nudge the pointer and end corner one physical pixel with the arrows. No extra confirmation. Holding `Ctrl` (copy only), `Alt` (pin and edit), or `Ctrl+Shift` (open export) on release commits immediately. Pressing `Ctrl+T` or launching silent screen OCR runs Windows OCR locally without creating a temporary pin and copies non-blank text to the clipboard while preserving the prior clipboard on failure or empty results; pressing `Ctrl+S` or launching silent quick-save writes an incremented PNG directly to the profile `saved/` folder. Both complete with a zero-focus corner toast offering `[Pin image]` (before fade-out clears the staged pixels) or `[Locate file]` in Explorer.
* **`Tab` precision & smart `Alt` boolean multi-region capture:** Pressing `Tab` before or during an ordinary region drag switches into boolean precision mode without submitting on mouse release. Without `Alt`, drag any of the 8 outer handles/edges to expand or tighten the outer bounds (cut-out holes remain locked at their original screen coordinates), drag the interior to translate the entire selection, or use arrow keys (`Shift`: 10 px) to nudge. Hold `Alt` and drag or click UI elements to add (`Union` outside or inside a previously cut-out hole) or cut out (`Subtract` starting inside kept pixels), with `Alt` system-menu activation suppressed in precision mode. Press `G` (or click the HUD gap control) to cycle `Transparent` / `White` / `Dark` gap fill, `Ctrl+Z` / `Backspace` to undo, and `Enter` / `Shift+Enter` / `Ctrl+C` to commit into a single pin, export dialog, or clipboard copy. Non-rectangular captures use SDR for every gap fill so no unmasked HDR original is staged. Transparent gaps pass clicks through in browse mode and remain drawable with annotation tools. `R` recalls the last rectangular capture, never the unmasked bounding rectangle of a boolean capture.
* **Static editing:** Rectangular Blur/Mosaic use the same effects as their brush
  counterparts. Text boxes have wrapping and padding; serial arrows keep the number's
  circle separate from its tip. Plain Unicode text pasted as a *new pin* becomes
  editable text; existing image and file formats take precedence. A malformed image
  on the clipboard is not silently interpreted as plain text.
  A fixed-width draft and its exported text use the same DirectWrite line
  breaks. Clicks and line navigation use those breaks, not the native text
  buffer's visual line numbers. Native clipboard and undo remain available.
* **Unified region crop/expand, strip cut/insert, and 90° pin rotation:** Use the primary editing toolbar's **Crop** split-dropdown button to choose **Box Crop** (unified 8-handle inward crop + outward canvas expansion), **Strip Cut**, or **Strip Insert** (with shared **Fill Mode** and **Seam Line** controls on the secondary bar; undo replaces any redundant reset button, and no rotation controls appear on crop bars). In **Box Crop**, drag any of the 8 blue handles (or drag a fresh box from inside the canvas) inward to commit a non-destructive `CropView`, or pull outward beyond the pin onto the desktop (`Alt`: symmetric opposite edges; `Shift` on corners: lock aspect ratio) to synthesize outer canvas bands using independent four-edge RGB555-sampled background colors, solid color, or transparency while showing a 1:1 mouse-passthrough desktop ghost frame alongside the union-anchored 12 DIP chrome-free pure-image preview; outward commits shift the pin's top-left by `(L, T) * scale` so existing desktop content stays stationary. In **Strip Cut** / **Strip Insert**, after 4 physical screen pixels of movement, cumulative per-axis travel and forward acceleration impulse permanently lock horizontal or vertical bands for the rest of that drag (`Alt` toggles cut/insert live). `Esc` (including `Alt+Esc`), right-click, focus/capture loss or a DPI change discards any active crop gesture. In **⚙ Pin settings** (adjacent to horizontal/vertical flip), **Rotate 90° counterclockwise** and **Rotate 90° clockwise** perform a `32×32` tiled lossless transpose, swap pin dimensions around the window's screen center within monitor work bounds, rotate vector/redaction/magnifier/callout anchors while keeping text and callout boxes horizontally upright (`0°`), and undo/redo in a single `Ctrl+Z`/`Ctrl+Y` step.
* **Spotlight and magnifier:** Add rectangular, rounded or elliptical openings to
  one shared mask (0–90% darkness, initially 60%, plus 0–48 px depth-of-field
  background blur computed off-thread without white fog wash; setting 0% darkness
  with >0 px blur yields pure focus bokeh, while 0% + 0 px holes stay selectable
  and draggable with handles). The magnifier has separate
  source and destination handles (150–800%, initially 250%). It samples a separate
  surface drawn after erase, blur and mosaic, before the mask and other magnifiers.
  If that surface cannot be obtained, preview skips the magnified content and a
  flattened export fails rather than sampling the original.
  Rasterization retains these dynamic layers. While either is present, ordinary
  annotations above them also remain editable; only lower highlighter/redaction
  layers can be rasterized, preserving mask order and the magnifier's sample.
* **Mouse pass-through:** On a static pin, finish or cancel any active edit first.
  Click the tray icon (or focus it and press Enter) to restore input to all pins,
  even without a registered shortcut. The default global toggle is `Ctrl+Alt+4`.
  Live and Art use different input paths.
* **Desktop layout:** Select pins or a group to align, compact, distribute or lay out
  a grid within each monitor's work area. Distribution needs at least three pins per
  applicable group. Layout undo does not move a pin that was independently moved
  after the operation. The tray can restore pins temporarily hidden by a shake.
* **Export:** Export the current display as PNG, white-backed JPEG, lossless WebP or lossy
  WebP with lossless alpha. A quality of 100 is still a lossy format, not a switch
  to lossless mode. Check the saved file for its actual byte count.
  HDR original export is separate: it exports source data, **not** a
  redacted image. Editable workspaces retain source data too. For sensitive content,
  remove the source pixels in the flattened output, or use coarse rectangular mosaic
  and inspect the result. Blur is not irreversible; neither the editable workspace
  nor an HDR original should be sent as a redacted copy.
* **Names:** Only explicitly enabling `{sourceApp}` or `{windowTitle}` in the local
  template requests that field at capture confirmation. A window title can contain
  a document name or page title; a file name you share can therefore disclose it.
  Missing data falls back to `Screen` / `Untitled`. Captured source names are not
  embedded as image metadata or sent as projection metadata.

## Tutorial Capture

Choose **More Capture → Tutorial Capture** from the tray, or assign `capture.tutorial`
in Shortcuts. Double-click a window or drag a region. Each session asks for a fresh
target. Wait for **Live**, then click inside the selection to add steps (up to 64).
While live, Otter keeps the latest view of that selection in memory. Pressing the
mouse button freezes the view from before the click; releasing without dragging
saves it with the press position. If no valid frame is ready, Otter reports the
missed step instead of capturing the destination page. It does not log keystrokes.
Pausing or changing the selection clears the cached view. Use **Snap** for the
current view, even while paused. Changing focus/full view affects future steps.
**Auto-mask** starts off. Enable it to scan each subsequent click or Snap offline.
Changing the switch does not change queued or previous shots. A failed scan leaves
the screenshot intact and shows a notice. Check the saved count before finishing.

Finish raises the review window once, without leaving it always on top.
In review, drag steps or use `Ctrl+↑` / `Ctrl+↓` with the list focused. Edit titles
and multiline notes. Double-click a list number or preview badge to override a number
(1–99) in place, or clear it to follow the step order.
Numbers may repeat; Markdown asset names always follow position. Drag on the fitted
preview to outline a control, click to reposition the marker, or switch the selected
step between full and focused views. Scroll over the preview to zoom toward the pointer,
drag to pan outside masking mode, or use `+` / `-` / `0` outside text fields to zoom
or fit. Inspection zoom never changes the pin, export or crop. Drop image files or
`Shift`-drag desktop pins into review to append a batch. Imported pictures start
without a synthetic click; click or drag to add a target. `Ctrl+Z` / `Ctrl+Y` undo
and redo guide changes outside the text fields. **Pin copy** (`Ctrl+E`) opens an
independent copy with the visible masks as individually editable objects.
**Deep edit** links a pin to the full source. Committed changes update the original
step even after switching rows or closing the pin. Edit tutorial masks and target
geometry separately in review. Delete and masking act immediately. Closing review
discards the temporary session.

Tutorial Capture does not automatically skip sensitive controls. If control lookup
fails, Otter estimates a box from the frozen image or frames the click. Windows capture
restrictions still apply. Check every screenshot and all text before sharing.
Cropping is not redaction. In **Mask area**, drag to add a mask, click a mask to
remove it, or choose **Clear masks** to remove all masks on the current step.
Automatic detection can miss content. Export flattens masks into output pixels
without modifying the editable draft. **Guide PNG** puts the number, title and note
above each screenshot, leaving only the target outline on it. The second PNG mode
places captions beside the highlighted controls and separates adjacent screenshots
with a contrasting rule and padding. Use the up chevron beside either PNG format to
preview without saving. Scroll, drag, use Page Up/Down or switch between **Fit image**
and **Fit width**. **Export PNG** saves the previewed pixels; `Esc` returns to editing.
If a linked pin changes, return to edit and reopen the preview. You can also export Markdown together
with its image assets, a self-contained HTML file, or print with a local printer or
installed PDF driver. If a long image cannot fit, use HTML or Markdown instead.

## Administrator capture

Double-click `otter.exe` for normal use. For a local administrator window,
choose **Exit** from Otter's tray, then right-click the same EXE in Explorer and
choose **Run as administrator**. Confirm Windows' prompt and use the usual capture
shortcut. The tray shows the current process's actual privilege. Exit and
double-click again for normal use. There is no second capture program, installation
step, elevated sign-in option or automatic relaunch. Ordinary sign-in startup is
still an explicit tray setting; neither kind of launch changes it.

Use a trusted copy of the whole portable package. Workspace ownership is still
exclusive; starting another instance does not take over a running desktop. Windows
may block drag-and-drop from ordinary Explorer into the elevated window; use
**Open image** instead. Use a normal session for Loom, extensions or device projection.

**Manual check:** Using a disposable profile, confirm normal tray status, exit,
cancel a right-click launch at UAC, then repeat and accept. Verify administrator
status and capture a non-sensitive administrator window with `Ctrl+1`. Exit and
double-click again: the workspace and ordinary tray status should return.
Compare `otter.exe --check-login-startup` before and after; the ordinary
Run setting must not change. The hidden package probes do not exercise UAC.

## Read-only workspace checkpoint check

`otter.exe --check-restart-checkpoint REVISION SHA256` checks the
published workspace checkpoint without starting a resident desktop. Supply an
explicit, existing test profile via `OTTER_NATIVE_PROFILE_DIR`, a positive
decimal revision and the lowercase digest of the *previously published* bytes.
The process must acquire the existing exclusive `workspace.lock`; it never
creates a missing directory or lock. It pins the original checkpoint, checks
the digest, restores those same bytes into hidden windows, checks the restored
revision and paints without registering capture keys. It will not substitute a
recovery copy. A digest from the caller is not proof of a trusted caller or
authorization to launch, register a task or release another process's lock.

## Verifying text paste without overwriting a user's clipboard

The default tests use an owned Win32 memory block or an injected text snapshot.
The checkpoint test runs the worker, native inline editor and on-disk reopen on
a private desktop. A private **desktop** does not isolate the system clipboard:
real cross-process `WM_COPY` is a separate acceptance test on a fresh private
**window station**. In an isolated test VM whose account can create stations, run:

```powershell
cargo nextest run --locked --manifest-path native/Cargo.toml -p otter-native --lib --features test-loom --run-ignored only -E 'test(external_editor_clipboard_creates_a_new_editable_text_pin)'
```

`CreateWindowStationW` returning `E_ACCESSDENIED` means the real clipboard test
could not start. Never fall back to `WinSta0` or change its permissions.

## Checking mouse delivery in an isolated Windows VM

1. Open [the local receiver](../../scripts/tests/pin-input-receiver.html) in a
   separate browser process. Confirm its process is not the Otter candidate's
   process. Move, pause, click, drag and scroll on the uncovered blue pad first:
   the page should count all five. Click **Before** to reset that row.
2. Cover the *whole pad*, but not the phase buttons or report, with an opaque,
   contrasting static pin. Repeat those gestures by hand. Choose **Pass-through**,
   enable the mode on that pin and repeat. Choose **Restored**, restore via
   the tray and repeat. Keep the pointer inside the covered pad during the drag.
3. Save the three rows and a desktop screenshot in each phase, with the cursor
   away from the sampled point: the same contrasting pin pixel must remain
   visible in all three. A stationary pause after a delivered move increments
   `hover`; `drag` requires a down, held move and up. These are browser-delivered
   events, not a count of Win32 messages. If wheel events also reach the covered
   pad in the baseline, that run is inconclusive for wheel delivery.
4. Repeat on the actual DirectComposition and software backends and record
   which was used. A backend fallback, `WindowFromPoint`, a synthetic event,
   or a passing unit test is not a physical-input receipt. Repeat tray restore
   with the optional restore shortcut unbound.

## Reproducing the lossy WebP budget probe

From the repository root, after `cargo fetch --locked --manifest-path native/Cargo.toml`,
use the source path reported by Cargo for the locked encoder. The probe compiles only
that crate (no optional features) and the allocation meter, not a second Cargo workspace.

```powershell
$m = cargo metadata --locked --offline --manifest-path native/Cargo.toml --format-version 1 | ConvertFrom-Json
$p = @($m.packages | Where-Object { $_.name -eq 'tiny-webp' -and $_.version -eq '0.1.1' })
if ($p.Count -ne 1) { throw 'Expected exactly one locked encoder' }
$src = ($p[0].targets | Where-Object { $_.kind -contains 'lib' }).src_path
$out = New-Item -ItemType Directory -Force .tmp/webp-admission
$lib = Join-Path $out.FullName libtiny_webp.rlib
$exe = Join-Path $out.FullName webp-encoder-budget.exe
rustc --edition 2021 --crate-name tiny_webp --crate-type rlib -C opt-level=3 $src -o $lib
if ($LASTEXITCODE) { throw 'Encoder build failed' }
rustc --edition 2021 -C opt-level=3 scripts/tests/webp-encoder-budget.rs --extern "tiny_webp=$lib" -o $exe
if ($LASTEXITCODE) { throw 'Probe build failed' }
& $exe
if ($LASTEXITCODE) { throw 'Encoder admission probe failed' }
```

The output reports elapsed encoding time, RIFF size and peak live allocator bytes
including input, for deterministic opaque/transparent/noisy frames. This is not a
measurement of total process working set, UI latency or the full export pipeline.
