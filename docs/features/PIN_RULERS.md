# Local pin rulers

The ruler button and focused-pin Alt+R enter measurement mode. Select and ruler
have mutually exclusive toolbar highlights. There is no top-left mode banner.
Only a local static pin accepts manual geometry; a populated external projection,
Live, a minified pin, a pending redaction, or an interaction lock does not.

The themed secondary toolbar has direct **Line** and **Angle** buttons, a split
**Visibility** button and a single-ruler toggle. Click the main part of
**Visibility** to cycle options, or its corner arrow to open Otter's buffered
popup. Each row shows its option's glyph and a separate checked state.

- **Ruler type**: line segment or angle.
- **Display and export**: shared between both types on this pin.
  - Hide outside ruler mode (default): retain completed rulers in memory,
    hide on exit, show again on re-entry.
  - Always visible: display on the pin without exporting.
  - Allow export: display and include completed rulers in explicit
    image exports and downstream Art image inputs.
- **Keep a single ruler** (off by default): a successfully completed new ruler
  replaces all previous rulers on this pin, including the other type. Drafts,
  degenerate edges, cancellations and handle edits do not clear the old list.
  Turning this off allows multiple rulers again.

A clean settings document defaults to line segment, hide on exit, and multiple
rulers. Changing these controls updates the current pin and the defaults for
new pins through the existing asynchronous app-settings transaction. Already
open other pins keep their choices. Restart reloads the defaults, not geometry.
Exit waits for a queued settings write; I/O failures retain the last saved file.
Ruler-only writes preserve other saved fields; they do not enable autosave of
unrelated runtime naming or cache changes.

Drag a line from its start to its end. Its label shows horizontal and vertical
pixel deltas, Euclidean distance, and signed inclination relative to horizontal
(positive counterclockwise in image space). An angle is created by dragging
from the first endpoint A to the measured vertex B, releasing at B, then moving
and clicking the second endpoint C. Hover previews B–C. The stored and painted
geometry is always [B, A, C]. The angle is in [0, 180] degrees. Drag an existing endpoint or
vertex to adjust it. On an unlocked local pin, right-click a visible line or
label to delete the topmost matching ruler. A miss or interaction lock keeps
the ordinary context menu.

Coordinates and readings use source-image pixels, not screen pixels or DIPs.
At most 128 rulers belong to one pin. Switching tools does not discard the
completed list. Escape exits; capture loss, focus loss and presentation changes
cancel only the draft. Replacing the source document clears the list.
Rulers are transient per-pin state, not new workspace/session vectors; closing
and reopening a pin does not restore them.

## Output boundary

The original editor and source pixels are never modified. The display and
explicit output use one line/label vector recipe. Exports append only completed
rulers to a detached editor snapshot, after the ordinary redaction path.
Drafts never enter output. A change to exported geometry or its export
permission invalidates pending output and Art input freshness. The explicit
image paths are detailed export, quick save, Shift-drag file export, and
stitch/compare source flattening. Art inputs reuse the existing local image-input
preparation path; this does not add execution, network permission, or a protocol.

Clipboard dual-format snapshots, AI handoff snapshots, automatic capture
archives, and source-image persistence do not receive auxiliary rulers.
Formal Art outputs are not rebaked as if they were editable pin sources.
On exceptionally tiny images, a label that cannot fit is omitted rather than
failing the pin render. The endpoint geometry remains visible.

## Verification boundary

`pixel_ruler_multi_window_tests` routes messages through actual private HWNDs,
capture and production painting. `pixel_ruler_output_tests` decodes actual
PNG bytes and prepared Art image-input objects, checking redaction and default
non-export. These use synthetic pixels and a non-input private desktop, not
physical foreground input, a real screenshot, or remote Loom delivery.

The dropdown owner follows the current pin's attached property/toolbar root
when a real button press activates that root. It never activates a window to
open a menu; the native popup's exact-foreground and capture gates remain.
`pixel_ruler_arrow_window_tests` routes lower-right pointer down/up through the
real BUTTON and queued property notification, including outside-release and
another-pin activation. On a non-input private desktop foreground is null:
that guard rejects menu opening, so these tests do not prove the full foreground
arrow-to-popup-to-selection experience. Physical menu acceptance remains manual.
