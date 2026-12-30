# Getting started with Otter

[Simplified Chinese](getting-started.zh-CN.md) · [Documentation](../README.md)

## Setup

Finish redacting and annotating a static pin, then right-click **Copy flattened PNG path for AI**. This copies a local cache path, not an image or command. Otter does not connect to an assistant. Ordinary `Ctrl+C` still copies the image.

On a static local pin, choose **Pixel ruler · drag to measure** or press `Alt+R` with the pin focused. Drag a line to measure in source-image pixels; release to keep it. `Esc` exits measurement. Hover without dragging to see visible color-run dimensions and margins. Those guides and unfinished rulers are never exported. Completed manual lines and angles are excluded by default. Choose **Display and export → Allow export** to include them in explicit image exports and downstream Art image inputs, but not clipboard copies or **Copy flattened PNG path for AI**. See [pin rulers](../features/PIN_RULERS.md#output-boundary).

With the text tool (`X`), click to type free text or drag horizontally to create a wrapped text box. For a leader bubble, enable **Leader bubble**, press to place the box, hold and drag to the target, then release to type. Drag the selected center to move the box while keeping its target fixed, or drag the tip to retarget it.

To review a pin, select the number tool (`N`). Click its badge control to cycle through
✓, ✗, !, ?, and numbers, or click the bottom-right corner arrow to pick directly from the badge menu. Click to place or drag to size a stamp.

With `Ctrl+1`, drag and release to pin immediately. Keep the left button down and pause the mouse; each arrow moves the pointer and the rectangle's end corner by one physical pixel without moving the anchor. Continue dragging or release at the adjusted corner. Hold Shift for a square or Space to move the rectangle. Holding `Ctrl` (copy), `Alt` (pin and edit), or `Ctrl+Shift` (export) on release commits immediately.

In ordinary region capture, pause over a control before dragging. If its bounds
are available, scroll up to select a larger container or down to return to the
control. Click to capture the highlight. Slow or unavailable providers leave
the window highlight in place; manual dragging works as before.

Ctrl-select two or more static pins, right-click one and choose a stitch
direction to make a new image without changing the originals.
Use **Configure stitch** for equal-width/height alignment and spacing. Gaps and
uncovered areas remain transparent in PNG; white source pixels stay white.
To save without adding a pin, choose **Export file…** and select a new PNG path.
On a pin wider or taller than 2400 px, press `Ctrl+S`, select PNG, then choose
16:9, A4, or type a page length in pixels. Leave **Single file** selected to skip
splitting. On a collision, earlier `_partNN.png` files stay in place.

Press `L` on a pin in browse mode to lock its size and position. To unlock it,
press `L` again or use its context menu. In history, type a dimension or date
to narrow the list.

- This guide uses English control names. Right-click the tray icon and choose **Language / 语言 → English / 简体中文** to change Otter's display language; no capability package is required.
- Windows 10 or 11 x64. Download the portable ZIP from GitHub Releases, verify its SHA-256, extract it completely and run `otter.exe`. Keep `otter_live_hover_hook.dll` in the same directory. The portable EXE is not Authenticode signed; `-internal.zip` files are development builds, not public releases.
- Capture, pins, annotations and Windows OCR work without Loom. Translation and Art require current Loom, installed capabilities and authorization.
- Workspace and settings default to `%LOCALAPPDATA%/OtterNative`, separate from historical releases. Use an absolute `OTTER_NATIVE_PROFILE_DIR` for an isolated test profile; do not overwrite a running profile or copy device credentials.

The selection is saved and applied without restarting after active modal operations finish.
Loom's Otter Connection settings can send the same change to one connected device.
This is separate from OCR translation and Loom's own language. See [display language](../features/DISPLAY_LANGUAGE.md).

## 1. Capture and pin

1. Launch Otter, press **`Ctrl+1`**, and select the area to capture.
2. Move the resulting pinned image to the desired desktop position for reference or further editing.
3. Use **`Ctrl+2`** for live capture or **`Ctrl+3`** for long capture. Source compatibility and resource limits are explained in [live capture](../features/LIVE_CAPTURE.md).

To close all desktop pins, including hidden, locked, and live pins, right-click
Otter's tray icon and choose **Clear pinned images** below **Edit image**.
It closes them immediately without confirmation and leaves source files and capture history intact.

UAC secure-desktop capture and overlays are unsupported. Live capture does not guarantee background input in every application or a fixed frame rate. See [security boundaries](../security/SECURITY_BOUNDARIES.md).

**Make a guide:** Choose **More Capture → Tutorial Capture** from the tray.
Double-click a window or drag a region. Wait for **Live**, then click to save the
view from just before the click, marked where you pressed. To show the result,
wait for it to load and use **Snap**, even while paused. Enable **Auto-mask** on the strip
to scan subsequent shots locally. Finish to reorder steps, edit numbers and notes,
or drag to frame a control. Scroll to zoom, drag to pan and press `0` to fit.
Double-click a list number or preview badge to edit it in place. Drop files or
`Shift`-drag pins to append steps. **Pin copy** is independent; **Deep edit** syncs
committed source edits back to the original step, even when you close the pin.
In **Mask area**, drag to add or click to remove. Export a PNG with captions above
each picture or next to the highlighted controls, with a divider between pictures.
Use the chevron beside either PNG button to preview the result. Scroll or drag to
read, choose **Export PNG** to save, or press `Esc` to edit. Export before closing review; drafts are
temporary. See [Tutorial Capture](../features/DESKTOP_CAPTURE_EDIT_EXPORT.md#tutorial-capture).

## 2. Edit and annotate

1. Select a pinned image and press **`Ctrl+E`** to show or hide the editing toolbar.
2. Use text, arrows, shapes, brushes, blur and other tools. Press **`Ctrl+Z`** to undo or **`Ctrl+Y`** to redo.
3. With focus on the pin, press **`Tab`** to open its parameter panel. Inside the panel,
   Tab navigates controls; **`Esc`** cancels an edited value or leaves the panel.
4. Press **`Esc`** to cancel the current gesture, selection or dialog first. When the pin is idle, Esc closes it; this is not deletion of the source file. Use **`Delete`** to delete a selected annotation.
5. Press **`Ctrl+S`** to save the selected image. In browse/pan mode, hold **`Shift`** to drag a PNG copy into File Explorer; editing tools may use Shift for their own actions.

In the export dialog, use the before/after controls above the preview to compare the effect, not the final file size. Confirm to encode the full-resolution image. Changes to the watermark here apply only to this export. To change the default for this PC, use the Otter settings in Loom Desktop.

To cover text completely, choose **Solid redaction** directly from the effect tool group on the primary toolbar, then drag a brush stroke or enable **Rectangular mask**. The default is opaque black, and **Mask color** opens the color picker for custom opaque redaction colors. Hold `Alt` when starting on a cached OCR line to cover its whole box without asking Loom to recognize it again.

Read more: [brush and Bézier editing](../features/BEZIER_EDITING.md) · [features and shortcuts](../FEATURES.md).

## 3. Use OCR, translation and Art nodes

Start Loom, install and enable the required capability packages, and complete Otter's connection and authorization. See [global Loom connection](../features/LOOM_CONNECTION.md) for connection, approval and reconnection details.

On a local static pin the OCR toolbar button, `Ctrl+4` and `Alt+4` use Windows OCR without Loom authorization. `Ctrl+T` in region selection also recognizes locally. Translation shortcuts depend on installed Loom capabilities and permissions:

| Shortcut | Action |
| --- | --- |
| **`Ctrl+4`** | Recognize locally and copy the full text. |
| **`Alt+4`** | Toggle OCR results; recognize and display them if none exist. |
| **`Ctrl+5`** | Translate cached OCR content, recognizing first if needed. |
| **`Alt+5`** | Toggle translation results, generating the required results on first use. |

Press **`Shift+1`** to open the Art menu, then choose an available capability to add a node.
The menu shortcut is built in; its candidates still depend on the capability catalog and authorization.

Connect nodes and assemble processing flows in Otter's node workspace; Loom supplies installed and authorized capabilities. Available nodes and parameters depend on those capabilities. OCR and translation overlays are mutually exclusive; toggling cached results does not repeat model requests.

To recover a Surface closed in this session, use the Loom menu to query closed Surfaces,
then explicitly confirm a recovery candidate. See [Surface recovery](../development/SURFACE.md);
this does not promise automatic recovery across processes or versions.

### Optional Orch compute (development build)

Use Loom's own executor on the Loom computer. On another Windows x64 computer, set
`OTTER_ORCH_PACKAGE_KEY` to the independently trusted publisher public key before launching
Otter without elevation. Connect to the intended Loom, then open **Loom · Orch compute**
in the tray menu. Select a local `C:` parent containing only trusted projects, then choose
**Authorize this Loom**. Build scripts run as your user, not in a sandbox. The Loom
administrator must also enable this device. Herdr sessions require a separate grant.
Disconnecting pauses compute; **Revoke compute access** clears the permission. See
[setup and verification limits](../features/LOOM_CONNECTION.md#managed-orch-compute).
This feature has not had a formal release, interactive desktop acceptance or a physical
three-machine test.

## 4. Project a pinned image to another device

A device here means an Otter receiver that supports the existing projection protocol and has completed the required connection and authorization. It does not imply compatibility with every client or platform. Start with two Windows computers running Otter and paired to the same Loom:

1. Connect both devices to the same Loom and complete pairing and approval. Enable receiving on the receiver; new deliveries require Receive or Auto for automatic acceptance.
2. On the sender, select a pinned image, press **`Ctrl+E`**, and open **Pin settings → Projection**.
3. Open the target device or device-group list and select an available target, then click Confirm. The sender shows success after a receipt; check that the image is visible on the receiver.
4. Once associated, later edits on the sender continue to synchronize. Deselect the target and confirm to stop projection; closing the panel does not stop an existing association.

QR-code and link invitations are also supported. Receive them through the tray's receive-projection entry or the image's import panel. See [image projection](../features/QR_PROJECTION.md) for invitation expiry, cross-Loom trust, receiving policies and two-way editing limits.

## Troubleshooting

For a **60 fps** region or window recording, direct MP4 writes to bounded local staging. Audio defaults to off without opening an endpoint. Explicit system sound includes playback from all apps, not just the selected window; device errors abort recording. Microphone input is unavailable. Choose the export folder after stopping; cancel to discard without publishing. Direct mode exports the whole MP4. Disable it before recording to trim; GIF and animated WebP also require silence. Missing frames are not filled with duplicates.

- Local OCR unavailable: check the Windows OCR language pack. For translation or Art, check Loom connection and authorization, and whether the corresponding package is installed and enabled.
- Receiver missing: check both connections, pairing approval and the receiving policy. A connected status does not grant every remote capability.
- Unexpected shortcut behavior: check whether an image, annotation or text input is selected and whether editing is still active. Follow the current shortcut configuration.
- Before reporting, search [existing issues](https://github.com/aiaimimi0920/Otter/issues) and follow [ways to contribute](../../CONTRIBUTING.md). Include the version, reproduction steps and sanitized screenshots. Do not upload keys, tokens or private screen content.

[Development and verification](../development/WINDOWS_NATIVE_BUILD.md) · [Tile wall mode](../features/TILE_TERMINAL.md)
