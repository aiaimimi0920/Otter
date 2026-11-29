# Otter features and shortcuts

Quick reference for the current main branch; older downloads follow their own release notes.

Static pins can [copy a local flattened PNG path](features/DESKTOP_CAPTURE_EDIT_EXPORT.md) for a CLI without sending the image to a service.

OCR and translation use shortcut bindings supplied by Loom's capability catalog, not built-in
features available without installation. Loom actions depend on current device authorization,
the capability catalog, and installed capabilities.

| Feature | Controls |
| --- | --- |
| Region, Live and scrolling capture | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` |
| Region element snapping | Before dragging in ordinary region capture, hover over a control. Wheel up to its parent, down to its child, then click the highlighted rectangle. |
| Lock one pin | Press `L` in browse mode, or toggle the lock in the pin menu. Unlike mouse pass-through, this keeps the context menu and copy available. |
| Find saved items | Type in the history window or choose **Search favorites…** in the pin menu. Search uses saved metadata, not image pixels. |
| Stitch selected pins | Select 2–16 static pins. Configure stitch offers equal-size alignment, spacing, background, and direct PNG export without creating a pin. The source pins remain editable. |
| Split long pins | In PNG export, split a pin wider or taller than 2400 px into numbered pages. Completed pages survive a later collision. |
| Review stamps | The number tool also places ✓, ✗, ! and ? badges. Click for the configured radius or drag to size. Stamps do not consume a number. |
| Leader bubbles | Drag from a target to a text box, type inline, then move the box or retarget the tip independently. |
| Hover pixel ruler | Static local pins can measure visible color runs in ordinary export pixels, using only the presented Otter surface. The guides do not become annotations. |
| Beautify | From the `Ctrl+E` edit strip or `Ctrl+S` export dialog; the last successfully exported style is remembered. |
| Pin editing | `Ctrl+E` for crop, brush, text, shapes, blur, mosaic and opaque redaction; `Ctrl+Z`/`Ctrl+Y` to undo/redo |
| Parameters and nodes | With a pin focused, `Tab` opens parameters and `Shift+1` opens the Art menu. `F6` enters/leaves the endpoint strip; use `Tab`/arrow keys within it, `Ctrl+Enter` to connect valid endpoints, and `F2` to focus the corresponding public parameter. |
| OCR and translation | With the required authorization, `Ctrl+4`/`Ctrl+5` execute commands and `Alt+4`/`Alt+5` toggle results. |
| Save and export | `Ctrl+S` saves; in browse/pan mode, hold `Shift` and drag a pin out to export a PNG copy. |
| Projection | Select authorized devices in pin settings and confirm sending. QR/link sharing has separate LAN v1 and public account v2 paths; neither is a fallback for the other. |

[English guide](guide/getting-started.md) · [Simplified Chinese guide](guide/getting-started.zh-CN.md) ·
[Live capture](features/LIVE_CAPTURE.md) · [Projection](features/QR_PROJECTION.md)
