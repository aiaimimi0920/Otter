# Long capture: replay and acceptance (internal 0.3.8.50)

This is a local engineering comparison, not a Release benchmark. The baseline is
the pre-pipeline working tree (internal .49), not the last committed revision.
The replay renders deterministic source frames, checks every accepted position,
and compares every output pixel including transparent corners. No browser,
network request, private screenshot or production profile is needed.

## Reproduction

From the repository root, with the local-fast cache idle:

```powershell
$env:OTTER_CAPTURE_BENCH = '1'
cargo test --locked --offline --manifest-path native/Cargo.toml --profile local-fast --config scripts/local-fast-cargo.toml --target x86_64-pc-windows-msvc --target-dir "$env:LOCALAPPDATA/Otter/DevBuildCache" -p otter-core --lib replay_cost_and_pixel_oracle -- --nocapture
Remove-Item Env:OTTER_CAPTURE_BENCH
```

Without the variable, the normal suite runs the two 63-frame small cases.
The extended run adds 200 frames and 1080p through 4K. Source timing is fixture
generation, not desktop readback. Append includes registration, mask updates and
archiving. Preview is timed separately. Compare the same profile, one process
at a time; do not impose wall-clock thresholds on CI. A result printed before
the final pixel assertions is valid only if the test exits successfully.

## Storage observations

`retained` is the increase in shared pixel leases after the last preview drops,
before ordinary composition. These are bytes, not process RSS. `sampled_peak`
samples at preview boundaries; it does not capture all temporary allocations.

| Input | Frames | Path | Before | After |
|---|---:|---|---:|---:|
| 320×210 | 63 | vertical | 8,870,400 | 6,351,360 |
| 320×210 | 63 | serpentine | 16,934,400 | 4,676,096 |
| 320×210 | 200 | vertical | 27,417,600 | 18,713,600 |
| 320×210 | 200 | serpentine | 53,760,000 | 12,738,560 |
| 1920×1080 | 63 | vertical | 273,715,200 | 182,538,240 |
| 2560×1440 | 24 | vertical | 206,438,400 | 153,354,240 |
| 3840×2160 | 13 | vertical | 265,420,800 | 225,607,680 |

Only byte-identical overlap can share storage. Animated content may save nothing.
Admission still reserves space for normal completion. Streaming does not remove
the 512-frame, 128 Mi input pixel or 64 Mi panoramic output pixel limits.

### Timing tradeoffs

Single local-fast runs, milliseconds, before → after. The final run used the
compiled test binary with no concurrent Rust build. These are observations,
not stable percentiles for short sequences or a claim of general speedup.

| Input / frames | Append p50 | Append p95 | Preview p95 | Compose |
|---|---:|---:|---:|---:|
| 320×210 / 200 vertical | 0.370 → 0.373 | 0.604 → 0.525 | 0.163 → 0.178 | 10.00 → 11.93 |
| 320×210 / 200 serpentine | 4.580 → 4.101 | 5.521 → 4.948 | 0.637 → 0.898 | 49.81 → 57.10 |
| 1920×1080 / 63 | 4.113 → 3.932 | 5.283 → 6.738 | 0.517 → 0.465 | 85.54 → 69.71 |
| 2560×1440 / 24 | 5.936 → 5.690 | 6.788 → 9.979 | 0.631 → 0.755 | 61.44 → 50.69 |
| 3840×2160 / 13 | 9.545 → 9.348 | 11.248 → 20.135 | 1.018 → 0.863 | 75.83 → 60.62 |

Packing compares and copies changed strips on the recording worker. At 4K the
12 measured appends make p95 the slowest append. Revisit tile-row assembly and
strip packing first if desktop traces show pauses; do not weaken overlap checks.

## Regression coverage

- Preview distinguishes unseen, suppressed, provisional, retained and exposed
  samples. A fully opaque picture can still have occluded pixels. The panel
  fixture checks both the preview and the full-resolution count before fallback.
- A pending sample can bring passive polling forward to 16 ms. It must not
  preempt wheel verification, bypass backoff or restart capture during finish.
  An up-to-date risk indicator halves normal fallback pan length, not wheel input.
- Repainted text at a band boundary is taken from one frame in both directions
  on both axes. A contradictory third view must leave position and count unchanged.
- Negative-coordinate turns and revisits reconstruct the originals. All three
  crops compare streamed and ordinary pixels; sink failure and cancellation stop
  output. The desktop PNG test decodes the file, checks color order, drops an
  unpublished result, cancels before and after staging, and rejects overwrites.

An additional private replay synthesized scrolls and final physical pans from
the supplied Baidu capture. View heights 1040, 845, 517, 411 and 600 produced
1704×3984 outputs. The right column and final 122 rows matched the reference;
body differences were respectively 0, 4, 10, 4 and 4 pixels. No output differed
from the corresponding .47 replay. Scanlines matched bitmap output byte for
byte. Sampled additional raster leases were 926,976 bytes versus 27,154,944
bytes for the full BGRA buffer. Neither figure includes PNG codec memory.
This is not a live website or interactive Windows acceptance test.

### Local verification scope

The unfiltered CI inventory contained the four pipeline cases and desktop PNG
case. `test(long_capture) | package(otter-core)` ran 637 tests with no failures;
7,559 were not run by this selection. A separate serial host run passed 23 tests
for finish routing, staged writes, message catalogs and edge hiding. Three
workspace doctests passed. The local-fast archive was compared byte-for-byte
with the EXE and hook DLL. Isolated startup probes on the unpacked EXE covered
workspace, external session assets, device recreation and three negative CLI
cases. These checks do not certify a full workspace run, release provenance,
signing, resident tray integration or a live browser.

## Crop turns (internal 0.3.8.51)

Two core regressions cover the transition from scrolling to physical crop movement:

- `short_pan_at_scroll_end_does_not_backfill_a_partial_toolbar`: a small first pan
  still contains the lower part of a stationary button. Check the previous body
  pixels and the minimap at three different scroll intervals.
- `horizontal_turn_does_not_reintroduce_the_rejoined_tail`: turn in either direction
  after a clipped list has been rejoined. Check the original list, the shared
  strip, a changed label with its original index, and the unrelated footer in
  both the bitmap and the minimap.

A separate private replay reconstructed 22 scroll/pan sequences from supplied
pixels at four crop heights (517, 600, 727 and 845). At height 727 and scroll
step 166, the old first 32-pixel pan changed 5,072 article pixels near the
toolbar. A subsequent 32-pixel lateral turn exposed 15,571 duplicate sidebar
pixels. Both counts fell to zero. The final complete rectangles matched the
reference before and after the turn, and streamed output matched bitmap output.
This is a reconstruction, not a recording of the original timing or live browser.

## Horizontal-to-vertical navigation (internal 0.3.8.52)

Chromium's Windows `HWNDMessageHandler::OnMouseRange` filters a vertical wheel
with the same `GetMessageTime()` as the last horizontal wheel. A quiet window
can report that same value across separate synchronous sends. Elapsed time on
the capture worker alone does not advance the receiver's queue clock.

Keep the wheel synchronous and single-shot. During the existing horizontal
paint interval, post only `WM_NULL` to the revalidated target. This gives the
receiver a chance to dequeue a fresh timestamp before the next vertical step.
The no-op is not proof of scrolling: only the captured frames govern fallback.
`vertical_wheel_after_left_pan_has_a_distinct_receiver_message_time` checks a
hidden Win32 receiver. The opt-in owned-window panorama test additionally
checks the page pixels, crop and panel after a left step at the bottom.

## In-page animation (internal 0.3.8.53)

The carousel tests use a ticker whose internal shift is 23 pixels per phase.
Holding still must not add a frame or lock the axis. After a real scroll the
page, not the ticker, sets the offset. Test both forward and reverse motion,
including a transposed page and physical crop steps. Compare the entire card
to a single observation, not just a few lines near the join. Check the dock
and body separately, then compare thumbnail samples and streamed rows.

Selection favours coverage before local contrast. The same-position path can
replace a faded sample only if all bytes outside the patch are unchanged.
No pixels are synthesized: if the viewport never shows a complete card, the
best observed portion may still be incomplete. Without enough surrounding
texture or with multiple competing shifts, a step can still be rejected.
Disabling the sticky filter bypasses the final single-source repaint.

## Clipped and scrolling comments (internal 0.3.8.54)

At a crop edge, a ticker can move 94 pixels while the page stands still.
Ignoring stationary pixels in the offset score then makes the ticker look
like a perfect page translation. Check stationary text in the same lanes,
including one-sided evidence inside the crop. When both layers move, compare
how widely independent matching cells span the page, not just how many
pixels voted. A short crop can hide every page anchor: check for reordered
lines, newly exposed text that has stopped moving, and matches confined to
a known animation. Ambiguous steps must not advance the capture. The extra
guard for a clipped animation is not an instruction to repaint more pixels.

A private replay reconstructed a chart, vote bar, rotating feed and docked
list from supplied images. Across ten height/step pairs and four schedules
(pause, single jump, small shifts and continuous rotation), 26 sequences
completed directly and 14 used simulated retries with the earlier phase.
The compared article and list pixels matched the reference in all 40. In
32 sequences a complete feed was visible and the output matched one such
observation. The other eight did not establish whole-card fidelity. A real
browser cannot be asked to replay the earlier phase; this does not measure
live retry success or reproduce the original timing.

An additional 30 moving sequences continued the rotation during up to three
retries. All 21 sequences at heights 600 through 1040 completed, as did one
at 517. Eight at 401, 480 or 517 stopped without advancing the mosaic: the
usable overlap had no distinctive article text outside the rotating strip.
The retry guard stores only an axis and a rectangle, not rejected pixels.

## Short crops and pauses (internal 0.3.8.55)

In a single physical viewport with a known axis, a rejected pair may still
have moving container edges on both sides of the animation. Check at most
384 profiles (512,000 sample positions). Require unique color transitions,
exact shared profiles and agreement across both flanks. Faint rules need
two preceding steps at the same displacement. A rule that moved with the
page and then stopped can instead confirm a pause, even if the animation
only started at rest. A fixed sidebar cannot supply that history.

Newly exposed links beyond the measured animation can be inside its padded
guard. Check their RGB samples and distinct rows separately to verify a
pause or a repeated step. Neither velocity nor a hash is sufficient on its
own. Do not swap in a sharper partial repaint that hits a toolbar or crop
edge after tiles overlap. No change to wheel delivery or the warning timer.

The same 30 moving replays now completed without retries, including the
eight short crops above. Another 30 inserted six rotating frames at each
pause near the card; none advanced or rejected a paused frame. All 60
matched the checked article and dock pixels. In 48, a full card had been
observed and the exported card matched one such frame pixel for pixel.
The other 12 had no full observation. In a separate schedule with motion
only during pauses, the 401-pixel crop rejected one paused sample without
advancing and continued. A new session with no history and only a cropped
feed can still reject an ambiguous pair. These are reconstructed inputs,
not timing or success-rate measurements from a live browser.

## Reverse scrolling after a lateral turn (internal 0.3.8.56)

`wheel_after_turn_keeps_one_uncut_list` and `wheel_after_turn_keeps_one_rejoined_list`
reproduced duplicate index pixels on the first upward wheel step, even though
the turn alone rendered correctly. Check the retained list, article, footer and
empty paper in both the minimap and bitmap after each of four wheel steps.
`wheel_after_turn_preserves_changed_label_and_its_index` checks that a different
link with an identical index survives as the document moves.

A private replay used the supplied 1708×4725 screenshot as a source of article
and list pixels. Eight reconstructed sequences varied crop height, left step
and dock position. At the turn and after each upward step the entire bitmap
matched the single-list reference. The final streamed rows also matched the
bitmap in all eight sequences. Original desktop events and timing were not recorded.

## Late wheel paints during fallback (internal 0.3.8.57)

One navigation step sends one wheel. A stationary first read now needs two
spaced current-frame confirmations on that axis before a crop can be tried.
Timeout and torn-paint recovery can observe but cannot authorize a pan.
Even after confirmation, a navigation crop must match its requested displacement
exactly: a delayed page repaint can produce a convincing match on the same axis
with a different distance. Discard that candidate on both sides of the worker
boundary and sample the original crop without sending another wheel.

The hidden-dialog test `bottom_then_three_left_pans_and_late_up_wheel_never_move_the_crop_up`
reproduced a nine-pixel upward crop jump before the fix. It checks a late third
sample, a repaint during candidate capture and uncertain delivery. The panel
test also rejects a 60px match for a 24px crop plus 36px of page motion in both
modes and checks the final pixels. In eight reconstructed screenshot sequences,
three left pans followed by four injected mixed moves per sequence left all 32
candidates uncommitted. After re-observation, all 40 bitmap checks (turn and
four return positions) matched the reference, including the dock. These are
scripted paints, not measurements of a live browser's timing.

## Returning up a lateral branch (internal 0.3.8.58)

After a left pan, two stationary rails can surround the scrolling article.
If changes span at least 12 of 16 rows, the rails alone cannot establish a
vertical pause. Explicit vertical navigation still has to prove a translation;
the same rule applies with axes exchanged. A bounded rotating card with
stationary text above and below still counts as a duplicate.

On an accepted step inside the displayed envelope, project the new viewport
onto the existing thumbnail immediately. Repaint the orange outline and update
the window hit region together. Keep the image, coverage and export crop intact
until the full preview arrives. An expanded envelope needs the new projection.
The private-desktop drag test checks both the intermediate paint and the final
reply, including a fixed desktop crop and panel.

In reconstructed screenshot sequences, all 20 two-rail cases previously stopped
at the first 36px return step. All 20 and 15 blank-left controls now reached
3000px of upward travel with matching worker and minimap coordinates at every
step. The eight late-paint sequences above still matched the reference at all
40 checkpoints. These tests use scripted frames, not live browser input.

## Preview scale (internal 0.3.8.59)

The slider has its own pointer capture and a fixed screen-space track during a drag.
The left endpoint fits the full envelope; 100% maps one captured pixel to one display
pixel. The work area limits the window, not the document. Oversized images follow
the active viewport. A drag reprojects the overview immediately; on release the
worker samples only the visible slice. An outdated slice is never drawn at a new
offset. Detail is optional under memory pressure and never replaces the overview
used for coverage, navigation recovery and export bounds.

## Manual checks on Windows

1. Use `Ctrl+3` with the right list only half visible. Drag down, let the page
   stop, then continue to the window edge. Check the last article line, list
   tail, rank numbers, moving scrollbar, and absence of extra floating controls.
   Include a first pan shorter than the search box. No part of its border or
   button should be pasted into the article.
2. Without releasing the viewport, move one or several steps left at the bottom
   and drag up continuously. While the page scrolls, the desktop crop must stay
   fixed. Check that the orange preview frame moves up with the article and can
   be grabbed at its new position, including with fixed content on both sides.
   Repeat with a fresh grab and a right turn. The first action should be a wheel
   at the original hit point, not a jump of the crop or the sidecar. Retrace
   in 2D and inspect the three crops. Confirm the panel stays in place and the
   last few ranks do not appear again below the list after either lateral turn.
3. Toggle Frame / Crop with `C` on a zoomed page. Confirm the viewport stays still,
   drag the four edges, bypass snap with `Alt`, and double-click one edge. Scroll
   again and verify only free edges grow. Compare Finish and Shift-click Finish:
   both should use the same blue outline and destination, without a file dialog.
4. Verify ordinary `Enter` and `Ctrl+3` still use the preferred output route.
   For a short crop, pause above, inside and immediately below a rolling
   feed. Let several items rotate, then advance one notch and reverse it.
   Check that the page stays put during pauses and that the first real
   reverse step scrolls the page rather than moving the selection.
   Check slow edge hiding on all four sides and the fast-impact exception.
5. Frame an auto-rotating comment, image or playing video with surrounding
   article text and a sticky list. Pause over two changes, then scroll through
   it, reverse and pan at the end. With filtering on, inspect both preview and
   output for a single readable card and one list, with no added scroll height
   while idle. Include a change during the list's transition into its dock.
6. Stop with only the first comment visible below the vote bar. Wait for a
   rotation, scroll until the last comment and the next link are visible,
   then pause again. Check the chart time axis and buttons occur once, the
   heading is intact, and the vote bar does not overlap the first comment.
7. Before and after a turn, drag the preview slider to 100% and back to fit. Check small
   text at native size, including on a scaled monitor near its lower right corner.
   Check that zoom alone does not scroll the source or move the desktop outline.
   Drag the orange frame after zooming, then compare export dimensions and content.
