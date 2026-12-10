# Otter features and shortcuts

Quick reference for the current main branch; older downloads follow their own release notes.

Static pins can [copy a local flattened PNG path](features/DESKTOP_CAPTURE_EDIT_EXPORT.md) for a CLI without sending the image to a service.

OCR and translation use shortcut bindings supplied by Loom's capability catalog, not built-in
features available without installation. Loom actions depend on current device authorization,
the capability catalog, and installed capabilities.

| Feature | Controls |
| --- | --- |
| Region, Live and scrolling capture | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` |
| `Tab` precision & smart `Alt` boolean capture | Press `Tab` before or during ordinary region drag to stay in adjustment mode. Drag outer edges/handles to resize (cutout holes stay anchored to their screen coordinates); hold `Alt` and drag/click inside to cut out or outside/in-holes to add regions; `G` cycles gap fill (`Transparent` / `White` / `Dark`); `Ctrl+Z` / `Backspace` undoes; `Enter` / `Ctrl+C` finishes into one pin or clipboard image. |
| Region element snapping | Before dragging in ordinary region capture, hover over a control. Wheel up to its parent, down to its child, then click the highlighted rectangle. |
| Two-point contrast picker | `W` locks or releases color A; `Shift+W` replaces it. With A locked, `Shift+C` copies the report; `C` copies the pointed color. Neither ends an active selection drag. In ordinary region capture, `Tab` still belongs to boolean refinement. |
| Pin palette | On a settled static pin, right-click **Extract dominant colors**. Hover to reveal where a color appears; with the source pin focused, `Tab` cycles color formats over a swatch. Click to copy a color (and update the unlocked brush), right-click to compare swatches, or use **Copy CSS** / **Pin card**. |
| Lock one pin | Press `L` in browse mode, or toggle the lock in the pin menu. Unlike mouse pass-through, this keeps the context menu and copy available. |
| Find & recapture saved items | Open **History** (`Ctrl+H`) from any pin's right-click menu or via `Ctrl+H`. Filter metadata in the sticky search bar, click a card to restore a 1:1 lossless full-resolution pin at its original screen coordinates (clamped inside active monitors), `Ctrl`/`Shift`-select cards and drag directly out to drop full-resolution PNGs, or hover `[⌖]` to recapture a saved region in place. In ordinary capture, press `R` / `Shift+R` repeatedly to cycle up to 12 recent regions. |
| Stitch selected pins | Select 2–16 static pins. Configure stitch offers adaptive alignment, spacing, and direct PNG export with transparent gaps. The source pins remain editable. |
| Split long pins | In PNG export, split a pin wider or taller than 2400 px into numbered pages. Completed pages survive a later collision. |
| Review stamps | The number tool also places ✓, ✗, ! and ? badges. Click for the configured radius or drag to size. Stamps do not consume a number. |
| Leader bubbles | Press to place the text box, drag to the target, then type inline. Move the box or retarget the tip independently. |
| Hover pixel ruler | Static local pins can measure visible color runs in ordinary export pixels, using only the presented Otter surface. The guides do not become annotations. |
| Beautify | The `Ctrl+S` export dialog previews effects as thumbnails, including the first-slot **Adaptive frosted backdrop** extracted from the image's own colors alongside preset gradients, solid/transparent frames, and custom colors. Saving the image does not remember its beautify style for the next export. |
| Pin editing | `Ctrl+E` for unified 8-handle region crop & outward canvas expansion, strip cut, and strip insert (with desktop expansion ghost and borderless live side preview), `90°` CCW/CW lossless rotation next to flip in `⚙ Pin settings`, Spotlight (0–90% dimming + 0–48 px depth-of-field background blur), brush, text, shapes, blur, mosaic and opaque redaction; `Ctrl+Z`/`Ctrl+Y` to undo/redo |
| Parameters and nodes | With a pin focused, `Tab` opens parameters and `Shift+1` opens the Art menu. `F6` enters/leaves the endpoint strip; use `Tab`/arrow keys within it, `Ctrl+Enter` to connect valid endpoints, and `F2` to focus the corresponding public parameter. |
| OCR and translation | With the required authorization, `Ctrl+4`/`Ctrl+5` execute commands and `Alt+4`/`Alt+5` toggle results; silent screen OCR (`capture.ocr`, tray, or `Ctrl+T` in region selection) recognizes a region directly into the clipboard with a corner toast and optional `[Pin image]` fallback. |
| Save and export | `Ctrl+S` saves; in browse/pan mode, hold `Shift` and drag a pin out to export a PNG copy (or drag any pin in a `Ctrl`-selected group of 2–32 static pins to batch-export all selected PNGs with a stacked count preview); silent quick-save (`capture.quick-save` or `Ctrl+S` in region selection) writes an incremented PNG directly to `saved/` without a dialog or temporary pin and offers one-click `[Locate file]`. |
| Projection | Select authorized devices in pin settings and confirm sending. QR/link sharing has separate LAN v1 and public account v2 paths; neither is a fallback for the other. |

[English guide](guide/getting-started.md) · [Simplified Chinese guide](guide/getting-started.zh-CN.md) ·
[Live capture](features/LIVE_CAPTURE.md) · [Projection](features/QR_PROJECTION.md)
