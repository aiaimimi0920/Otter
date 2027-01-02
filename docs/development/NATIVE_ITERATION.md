# Native development loop (Windows)

Use the smallest command that exercises the changed behavior. The package,
features and Cargo profile select what to **compile**. A Nextest filter selects
what to **run**. A green filtered run alone does not prove every intended case
was present. Pick **one** first step, not a sequence of builds:

1. Pure logic or calculations: edit the model and its tests together. Start
   with its library below; do not compile an EXE to validate arithmetic.
2. Window, input, timer or worker wiring: use a host domain or an existing
   [cross-package batch](#cross-package-unit-regression-without-product-targets).
   If host test discovery must also be proven, go straight to
   [inventory and execution](#one-host-build-for-ci-inventory-and-execution)
   unless the scoped features themselves changed.
3. User-visible behavior needing a hand-test: build the functional pair once
   after the logic is stable. Release, desktop and CI gates are independent.

If a warm edit exceeds 60 seconds, check `Otter admission (ms)` first, then
Cargo's `Finished` time and the Nextest summary. A long queue, a recompiled
host and a slow test call for different fixes. Do not change profiles, start
another writer or narrow the test name to diagnose a cold compile.

Run from the checkout root:

```powershell
npm run test:changed -- -PlanOnly
npm run test:changed
npm run test:focused -- -Domain capture-model
npm run test:focused -- -Domain capture-native
npm run test:focused -- -Domain pin-edge
npm run test:focused -- -Domain pin-native
npm run test:focused -- -Domain ui-text
npm run test:focused -- -Domain menu-layout
npm run test:focused -- -Domain annotation-input
npm run test:focused -- -Domain session-vectors
npm run test:focused -- -Domain editor-model -Filter 'test(undo) | test(redo)'
npm run test:focused -- -Domain core -Filter 'test(/long_capture::(automatic|stable|recording_schedule)::/)'
npm run test:focused -- -Domain updater
npm run test:focused -- -Domain delay-input
npm run test:focused -- -Domain export-layout
npm run test:focused -- -Domain interaction
npm run test:focused -- -Domain ocr-formula
npm run test:focused -- -Domain prefs-model
npm run test:focused -- -Domain ocr-scan
npm run test:focused -- -Domain beautify
npm run test:focused -- -Domain surface-layout
npm run test:focused -- -Domain export -Filter 'test(projection_beautify_wraps)'
npm run dev:instant
```

| Owner | `-Domain` | Compilation boundary |
| --- | --- | --- |
| Library | `interaction`, `core`, `media`, `runtime`, `session-store`, `surface-engine`, `relay-loom`, `desktop-kit`, `render-surface`, `preferences-ui`, `surface-ui`, `relay-ui`, `capture-ui`, `record-ui`, `updater` | Only that library's test target and its dependencies; no host link |
| Session persistence, settings documents, capture history and clipboard cache | `session-io`, `settings-doc`, `capture-history`, `clipboard-store` | `otter-session-store`; no host link |
| Surface workers, image decode extensions and ANGLE shader engine | `surface-workers`, `shader-engine` | `otter-surface-engine`; sibling to `otter-session-store`, no host link |
| Live Relay, Loom bridge/protocols, Art execution, Device auth, Projection, Barcode and non-desktop Tile runtimes | `relay-protocol` | `otter-relay-loom`; no host desktop link |
| Native menus, modal chrome, Graphite strip/modeless theme, color picker, file/folder dialogs and clipboard base | `native-menu-ui`, `desktop-chrome` | `otter-desktop-kit`; real Win32 test HWNDs, no host link |
| DirectComposition/D3D11/D3D12/Software rendering surfaces, retirement and ruler surface | `render-surface-gpu` | `otter-render-surface`; no host link |
| Direct2D Preferences dialog, Beautify/Watermark modals and blind watermark detector | `preferences-dialog` | `otter-preferences-ui`; no host link |
| Surface windows, native embedded controls, Tile windows/terminal and Surface batch/recovery runtimes | `surface-window`, `tile-window` | `otter-surface-ui`; no host link |
| Live Relay viewer windows, sessions, observations and remote trigger UI | `relay-window` | `otter-relay-ui`; no host link |
| Capture acquisition, region/boolean selector, loupe HUD, wait dialogs and `capture_job` | `capture-selector` | `otter-capture-ui`; no host link |
| Screen recording HUD, countdown/frame/webcam overlays, export studio dialog and codecs | `record-studio` | `otter-record-ui`; no host link |
| F4 seconds / export dialog dimensions, wheel, focus reveal and drag math | `delay-input`, `export-layout` | Dependency-free `otter-interaction`; use `interaction` for keyboard and number rules too |
| Number fields and keyboard traversal | `field-input` | `otter-interaction`; no native controls |
| Pin and board toolbar stacking, edge snaps and collapse | `toolbar-placement` | `otter-interaction`; no window, monitor query or wall-clock timer |
| Rectangular and boolean selection, pin sizing and settings panel bounds, image page planning and copying | `capture-model`, `pin-geometry`, `export-split` | `otter-core`; no selector HWND, encoder or disk publication |
| Edge contacts, threshold, work-area geometry and long-capture policy | `pin-edge` | `otter-core`; for zoom math use `pin-geometry` |
| Static/Live edge slides, hover grace, restore position, wheel packets and opacity | `pin-native` | Windows `otter-media`; private test HWNDs and a controlled clock, no product window or renderer |
| Frozen selector input, Z-order hits, redraw decisions | `capture-native` | Windows `otter-media`; real fixture HWNDs, no host link. Use host `capture` for actual selector windows, rendering, clipboard and realtime/boolean flows |
| Save, clipboard and drag patterns, sanitization and allocation | `export-naming` | `otter-media`; includes file collision fixtures, not desktop state |
| Pin/board stroke entry, bounds, modifier and OCR snapping | `annotation-input` | `otter-runtime`; includes shape settings, freehand, brush motion, rectangles and numbering. Use `canvas` for desktop dispatch and selection |
| English and Chinese Fluent resources, message arguments and source references | `ui-text` | `otter-ui-text`; tests read host source but do not compile the host |
| Native menu page capacity, card hits, column widths and thumb drag | `menu-layout` | Windows `otter-media`; no HWND, GDI measurement or host link |
| Session vector import, write-back, layer order and DPI | `session-vectors` | `otter-runtime`; use host tests for window metadata, projection merging and file publication |
| Annotation transactions, styling, undo and redo | `editor-model` | `otter-runtime`; not the overlay or tool panel |
| Offline formula grouping, recovery and plain-text fallback | `ocr-formula` | `otter-media`; use host `ocr` for actual Surface gestures and native recognition |
| Preferences policy / OCR masking geometry | `prefs-model`, `ocr-scan` | `otter-core` library, narrowed to the owning module |
| Template rendering | `beautify` | `otter-media` library, narrowed to `export_beautify` |
| DirectWrite, text selection, style inheritance, image/grid measurement and reflow | `surface-layout` | `otter-media` library; use host `surface` for presentation, pixel output and window integration |
| Single host area | `live`, `surface`, `save`, `capture`, `loom`, `canvas` | One corresponding `test-*` feature |
| Host export panel / settings | `export` | `test-capture,test-save` |
| Host OCR / silent capture | `ocr` | `test-capture,test-loom`; pure text/code algorithms belong to `core` |
| Unbounded host impact | `host` | Explicit unscoped host library, not integration tests |

`test:changed` reads staged, unstaged and untracked paths against HEAD (both
sides of moves). It ignores documentation and `version-state.json` only. When
all other paths match `scripts/dev/FocusedDomains.ps1` it runs the union of
package-qualified selectors in **one** Nextest invocation. An empty diff,
unknown path, host adapter or manifest stops before Cargo. Use an explicit
scope for a known subtask in a mixed checkout. This is not a CI selector,
commit-range check or proof of downstream coverage. Inspect selected names;
`--no-tests=fail` catches an empty run, not one empty branch of a union.

If the unscoped host is already warm after inventory, keep `-Domain host` and
change only `-Filter` unless testing the feature gates themselves. A new scoped
feature combination can be more expensive than filtering the full binary.

Combine related edits and their tests before compiling. These commands run
Nextest with `--locked --offline --lib --no-tests=fail`. Keep the same domain
when changing only `-Filter`: Cargo reuses the exact current binary if fresh,
including after a shell restart. Never pick a previous EXE by filename or mtime.
The module shortcuts intersect their scope with the **entire** optional
filter. They do not produce new feature variants. Use the library domain to
include siblings (e.g. `core` for the classifier as well as OCR geometry).
Scoped features do not remove production code or all shared fixtures. Private
Surface controls, window and tile keyboard tests use `surface`; shared resource,
relay, lease and session tests also run under `live`. Fixture methods needed by
Local Art, sticker and worker tests remain accessible outside those gates.
Private JavaScript engine tests use `surface`; Live also retains viewport,
pointer and resize integrations. Use `live` for relay control and input queues,
`loom` for relay locale, and `live`, `loom` or `surface` for Art preparation.
Projection save/recovery cases stay available for `export`.
No flags are required for CI discovery. Use
`-Headless` only for the documented non-foreground subset. `-PlanOnly` displays
the plan without joining a queue, compiling, or creating a target directory.

Use `npm run check:fast` for a standalone nightly library typecheck, not just
before testing the same inputs. For moved/renamed host tests confirm **exact**
identities in the unscoped inventory (`npm run test:inventory` for full; for
slim apply the real CI selector as described in the repository instructions).
Inventory is not execution. `npm run test:full` includes workspace Nextest and
doctests. Neither replaces interactive or release acceptance. See
[Windows build and CI](WINDOWS_NATIVE_BUILD.md) for the formal gates.

### Cross-package unit regression without product targets

Choose **one** route for the current edit, not a sequence of gates:

| What changed | Local command | Scope |
| --- | --- | --- |
| Shared draft or snapping logic | `npm run test:batch -- -Flow annotation -LibrariesOnly` | 8 runtime cases, no host |
| Edge and wheel controllers | `npm run test:batch -- -Flow pin -LibrariesOnly` | 10 core + 7 media cases, no host |
| Pin settings dimensions, placement, field display and applied edits | `npm run test:batch -- -Flow pin-settings` | 2 core + 1 surface-ui + 9 host regressions |
| Existing pin/board routing, rendering or OCR lifecycle | `npm run test:batch -- -Flow annotation` | Runtime plus 33 host cases |
| Existing pin/Live wiring and presentation | `npm run test:batch -- -Flow pin` | Core and media plus 28 host cases |
| Existing toolbar windows, drag cancellation and owner motion | `npm run test:batch -- -Flow toolbar` | 7 interaction + 23 host cases |
| Existing language changes and menu accessibility | `npm run test:batch -- -Flow locale` | 14 text contracts + 3 relay-loom + 3 desktop-kit + 16 host cases |
| Menu geometry with cascade, accessibility and panel consumers | `npm run test:batch -- -Flow menu` | 7 media + 17 desktop-kit cases, no host |
| Mandatory host discovery | `npm run test:inventory -- -LocalChanges -Flow annotation` | CI tier list, then the exact flow; substitute `pin` or `-Cases` as appropriate |

The [annotation](../../scripts/dev/test-flows/annotation.txt),
[pin](../../scripts/dev/test-flows/pin.txt),
[pin settings](../../scripts/dev/test-flows/pin-settings.txt),
[locale](../../scripts/dev/test-flows/locale.txt),
[menu](../../scripts/dev/test-flows/menu.txt) and
[toolbar](../../scripts/dev/test-flows/toolbar.txt) lists freeze specific regressions,
not every future case in a module. Keep one exact Nextest row per line. Update
names when moving tests. Use `-Cases` instead of `-Flow` for a different exact
set (same format and limits as below); include **all** newly affected cases.
Use a focused domain instead when you need the entire module or a scoped gate.

Batch checks each row against a filtered default-profile list before running
it. A missing or ignored case blocks the run. It selects only the requested
library packages (`-p` per owner, `--lib`), including the unscoped host only
when named. It does not request unrelated test harnesses or the normal host library for
product EXE/integration targets. It can still rebuild the large host harness.
`-LibrariesOnly` is explicit and only valid on named batches. Neither mode is
CI discovery, an EXE check, or real desktop acceptance. Preview with `-PlanOnly`.

Local warm sample, unchanged Rust inputs: the **same 41** annotation rows took
10.44 s with full local inventory and 9.00 s with Batch (both timed through
PowerShell). An earlier runtime/host edit spent 350 s on library preparation
and another 120 s building the normal host and downstream targets. Batch omits
the second target set by construction; these are **not** before/after timings
for that edit. Use the per-step `Otter Batch (ms)` or `Otter Inventory (ms)`
lines to distinguish list/build and run time from admission. Each Nextest
step includes Cargo freshness checks; do not sum the nested Cargo times again.

For the existing pin-settings boundary, a prior workspace inventory compiled
all test harnesses and CI-profile targets before running the exact 12 rows in
503.61 s. The first warm Batch sample passed all 12 in 37.47 s (27.821 s test
execution). A later run through the named `pin-settings` flow also passed all
12: admission mutex/capacity 3/77 ms, filtered list 1.934 s, Nextest run call
23.619 s, and test execution 21.615 s (28.91 s command wall). These observations
are not a paired speedup or source-edit benchmark; cache state and outer command
overhead differ. The flow makes this bounded local route repeatable. Use
`test:inventory -- -LocalChanges -Flow pin-settings` instead when CI discovery
or move coverage is required; a changed host test must still be checked against
the actual CI inventory.

### One host build for CI inventory and execution

For a host test move, do not build a second scoped test binary **just** to
run the affected cases. Give `test:inventory` the exact
rows (binary ID, one space, module-qualified case name) separated by commas:

```powershell
$cases = @(
    'otter-core preferences_model::tests::preferences_cache_megabytes_round_trip_every_byte_without_rounding'
    'otter-native desktop::composition::relay::sessions::tests::terminal_classification_keeps_revocation_and_window_failures_visible'
) -join ','
npm run test:inventory -- -LocalChanges -Cases $cases
```

`-LocalChanges` runs the same `ci_test_tier.py` decision on staged and
unstaged changes against HEAD plus untracked non-ignored files, counting both
sides of moves. It does not read or overwrite CI scope/output files. A `slim`
decision passes its filter only to the CI list; `full` omits `-E`. An empty or
docs-only delta, Git failure or invalid decision stops before Cargo. Omit the
switch for an unconditional full list. This local delta does not include
earlier commits: use the actual event scope and tags for a PR or push.

Local `test:inventory` and `test:full` first run `cargo test --workspace --lib
--no-run` with the same lock, target and offline policy as the next step. This
prepares the library test executables without running them, so Cargo does not
compile the large host test harness alongside the regular library needed by
the EXE and integration tests. A failed preparation stops the command. This
is not `cargo check --tests`, a second feature set, or a replacement for any
Nextest, doctest or CI gate. Focused runs and nightly checks skip this stage.

With `-Cases` the command streams the tier's workspace list with the CI profile, checks every
row case-sensitively and runs only those pairs with the default profile in one
lease. Both steps use the same Cargo inputs, without scoped features. Cargo
still checks freshness. Missing rows or a failed list stop execution; check
the Nextest summary for the actual result. Supply up to 64 distinct rows and
6,000 characters. Omit `-Cases` for the original list-only command. Pass
`-PlanOnly` to preview either plan without joining the lane.

This does not validate a changed scoped gate, a different event range, a restricted
worker, or a real desktop. Keep those checks separate. Ordinary library edits
do **not** need this expensive workspace command.

For changes to these local tools, run `npm run test:dev-tools -- -FixtureRoot <directory>`
with an existing disposable C: directory outside the checkout. The suite uses
an isolated junction, a private mutex and short child processes. On Windows
it compares the locked, offline `cargo tree` subgraphs below the hover hook
in the host and its dependent test packages. It follows deduplicated `(*)`
edges by package and feature set, including proc macros first encountered
under another parent. It also checks the host's default and no-default barcode
features. It does not compile or launch Otter.

## Concurrent tasks and cache ownership

1. Check branch, pending changes and active writers. Use one coordinator per
   checkout. Parallelize read-only review, not uncoordinated edits. A second
   independent writer needs a separate, persistent local C: worktree. A new
   tree starts at a commit and does **not** inherit in-progress fixes.
2. The stable cache is `native/target`. Nightly uses `native/target-nightly-check`.
   Local EXE builds keep the primary checkout's `%LOCALAPPDATA%\Otter\DevBuildCache`;
   linked trees use `worktrees\<path-key>` underneath it. Each profile has its
   own output directory. Keep `otter.exe` with `otter_live_hover_hook.dll`;
   close that instance before rebuilding. Do not create disposable Cargo caches.
3. Functional builds, focused tests, fast checks, inventory and full tests use
   the same per-user Windows session mutex. Admission is bounded; contention
   does not authorize a second writer, stale results or process termination.
   Jobs are selected **after** admission: six normally, three with competing
   compilers or less than 6 GiB available, also three on unavailable readings.
   Raw Cargo and external projects do not automatically take the mutex. When
   `rustc` and `lld-link` commit at least 4 GiB together or one commits 3 GiB, admission waits for
   available RAM or for the competing compiler to drain, within the same
   30-minute deadline. The threshold is 12 GiB for host tests, inventory and
   full tests (retuned from 18 GiB in Phase 3 after measured host peak dropped
   to 5.09 GiB), 8 GiB for Medium UI/media/runtime subcrates, 3 GiB for Light
   subcrates, and 6 GiB otherwise. Batch uses the highest tier among its selected owners. Without
   a competing heavy compiler neither threshold blocks a build. A command
   waiting for external capacity releases the idle mutex: at 8 GiB, for
   example, a library may start while a host test waits. After each wakeup
   the host must reacquire the mutex and recheck capacity within the original
   deadline. Active builds retain the mutex for the entire run. The check
   does not stop another build, reserve physical RAM or prevent an
   uncoordinated compiler from starting later. `Otter admission (ms)` separates
   time waiting for the lane (`mutex`) from the external pressure check and
   wait (`capacity`). Both are included in end-to-end measurements. For a
   separately coordinated heavy command, enter the lane in the same PowerShell
   thread, run the command once, check its exit code, and release in `finally`:

```powershell
. ./scripts/dev/BuildLane.ps1
$lease = Enter-OtterBuildLane
try {
    cargo test --doc --locked --offline --manifest-path native/Cargo.toml -p otter-core --jobs (Get-OtterBuildJobs)
    if ($LASTEXITCODE) { throw "Doctests failed: $LASTEXITCODE" }
} finally { Exit-OtterBuildLane $lease }
```

## Repeatable probes

Use a single isolated checkout. Record the base, pending changes, toolchain,
jobs and external compiler activity. Run sequentially, not under overlapping
benchmarks. Use `cold` only on a genuinely cold cache; never clean a warm one.
The meter does not change files or pick a program based on the scenario label.

```powershell
$ps = @('powershell.exe', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File')
$build = $ps + @('scripts/build-native-local-fast.ps1', '-Profile', 'dev-instant', '-Timings')
$run = $ps + @('scripts/test-native-focused.ps1', '-Domain', 'prefs-model', '-Timings', '-Filter')
python -B scripts/measure-native-iteration.py noop -- @build
python -B scripts/measure-native-iteration.py test -- @run 'test(preferences_cache_megabytes_round_trip_every_byte_without_rounding)'
python -B scripts/measure-native-iteration.py reuse -- @run 'test(wheel_accumulates_precision_deltas)'
```

After warming, change one function per step, not just an mtime. For a stable
non-shipping probe wrap the following value in `std::hint::black_box(...)`,
leaving previous edits in place until the series finishes:

| Label | Input immediately before the measured command |
| --- | --- |
| `noop` | Same build twice without edits; time the second |
| `ui` | `preferences_scroll.rs`, right-hand side `pos` of the scroll assignment in `move_viewport`; build the pair |
| `ocr` | `local_ocr_offline.rs`, pass the reborrow `&*doc` to `to_attachment_payload` via the probe; build |
| `core` | `native_ocr_codes.rs`, receiver `ocr_text` before `trim` in `merge_ocr_and_codes_text`; build |
| `exe` | Restore only those probes, verify original file hashes and build the final clean-of-probes pair |
| `host` | Separately measure the host via `-Domain export -Filter 'test(projection_beautify_wraps)'`; warm `prefs-model` before the next edit |
| `test` | Add `1_048_578` to the byte cases in `native/otter-core/src/preferences_model.rs`; run `test(preferences_cache_megabytes_round_trip_every_byte_without_rounding)` |
| `reuse` | Same test target, different filter only, e.g. `test(wheel_accumulates_precision_deltas)`; then restore the test file |

Use `python -B scripts/measure-native-iteration.py ui -- @build`, substituting
the appropriate label and command for each row. Keep each Cargo timing report
before the next invocation. The last JSON line includes wall seconds (including
queue and shell startup), cumulative user + kernel CPU seconds, the job's peak
committed bytes (not working set), process count, status and exit code. Measure
noninteractive commands only: the Windows Job bounds the process tree to 32
active processes and 90 minutes, and terminates surviving descendants on exit.
Never benchmark an install or an interactive application with that wrapper.
Cargo's host library frontend and codegen intervals are distinct; the binary
unit includes final linking, not a separately measured linker-only duration.

## Measured local baseline

Windows x64, 6 cores / 12 threads, 32 GiB, rustc 1.95.0, Nextest 0.9.152.
Single observations on a linked tree based on `ce9c1f2b` with local changes,
not confidence intervals or a comparison against release. The initial series
used a new `dev-instant` cache. It preceded the external-memory admission
guard and the restoration of the updater's size override. Another checkout
was compiling during several of the runs. The numbers include the wrapper.

| Scenario | Jobs | Wall s | CPU s | Peak commit GiB |
| --- | ---: | ---: | ---: | ---: |
| Cold functional build | 3 | 806.0 | 1276.0 | 7.12 |
| No edits | 3 | 4.4 | 5.5 | 0.14 |
| UI edit → EXE + DLL | 3 | 125.7 | 116.5 | 7.45 |
| OCR edit → EXE + DLL | 3 | 131.5 | 114.1 | 7.44 |
| Core edit → EXE + DLL | 3 | 126.0 | 101.0 | 7.43 |
| Restore probes → EXE + DLL | 6 | 131.0 | 146.6 | 7.44 |

The UI edit spent 68.71 s in the host library frontend and 47.06 s in codegen;
the entire binary unit took 5.49 s. A linker swap alone cannot reach the 90 s
UI goal in this sample. For core and updater edits, do not rebuild a functional
EXE just to test library logic. A cache hit is not an edit-time measurement.

The final functional pair after the updater profile and host edits took 362.0 s
(three jobs, 257.8 CPU s, 6.19 GiB peak commit). This was a multi-input rebuild,
not another one-function sample. Another compiler started during the build;
available memory fell to 1.1 GiB. Admission control only coordinates participants.

The stable test target is separate from the functional EXE. These are different
workloads, not paired speedups. The host rows used the same `export` features:

| Scenario | Jobs | Wall s | CPU s | Peak commit GiB | Nextest run s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Prepare scoped host, 7 cases | 3 | 514.2 | 582.2 | 12.11 | 3.512 |
| Edited test, successful retry, 1 case | 6 | 279.4 | 178.2 | 14.27 | 0.254 |
| Change filter only, 1 other case | 6 | 22.9 | 8.3 | 0.14 | 1.182 |
| Rebuild core + updater, 18 cases | 6 | 89.4 | 97.0 | 0.87 | 35.366 |

The retry is not a clean first-edit sample: the first link failed after 191.8 s
because Windows still held the previous test image. For a sharing violation,
check the exact `target/debug/deps` path and wait for any live owner. Only after
confirming the owner exited and no other writer is active, set that one stale
image aside; do not clear the cache or stop a different task. The filter-only
run had no compiled units. It still paid shell, Cargo and test discovery costs.
The scoped host exposed 5,043 cases: selecting one did not meet the 30–60 s
edit goal. Prefer a library boundary for independent behavior. The ignored
standalone updater worker trial requires its isolated AssetLibrary fixture.

The unscoped workspace CI **inventory**, not a test run, took 1,401.9 s
(1,198.3 CPU s, 16.86 GiB peak commit) with concurrent external work. The
list included all five newly gated Surface roots, both shared fixture roots,
18 moved long-capture cases and 18 enabled updater cases. The next command
reused those workspace targets (3.54 s Cargo) and ran eight exact-name tests
(12.925 s Nextest, eight passed). Do the inventory once when changing discovery,
not on every ordinary UI edit.

## Follow-up: testing below the host

The same preferences byte-round-trip case now lives in `otter-core`. After
warming that target, the edit added cases at and around 1 MiB and a matching
preset, and checked order, length and exact selection. A second edit added
cases one byte below and above the actual 256 MiB preset. No other compiler
was present at the start of that run. The observations are not a controlled
speedup: job counts, edits and competing loads differed.

| Scenario | Jobs | Wall s | Admission s | Cargo s | Nextest s | Peak commit GiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Edited preferences test under contention, 1 passed | 3 | 116.3 | 88.70 | 19.46 | 0.129 | 0.93 |
| Second edit to the same test, 1 passed | 6 | 19.9 | 0.20 | 11.73 | 0.101 | 0.92 |
| Filter only, wheel test, 1 passed | 6 | 10.6 | 0.14 | 0.68 | 0.093 | 0.12 |
| Prepare media library, 8 passed | 6 | 174.0 | 0.14 | 167 | 0.789 | 4.76 |

The preferences test target contained 714 cases and did not link the host.
The first edit took about 27.6 s excluding admission, but still missed the
60 s wall goal under contention. The second compiled only `otter-core` and
met the goal end to end. The media row includes compiling dependencies
for that library target; it is not a warm edit. Do not use these measurements
to predict interactive latency, full discovery or production build time.

This batch changed the scoped gates themselves. Comparing every name in the
`export` binary showed exactly 5,043 → 4,724: 18 moved into libraries and 301
belonged to private Surface/Live trees. All 15 selected host cases passed.
The multi-input scoped rebuild under contention took 1,618.7 s end to end
(3 jobs, 14.02 GiB peak commit, 6.60 s executing tests). The host test unit
alone took 1,547.36 s. Two `otter_native` compilers overlapped; available RAM
fell to 1.4 GiB. This is **not** a one-test edit or a controlled speedup.
That run preceded the 18 GiB host-test admission rule. Avoid doing both builds
when a single workspace target covers the validation contract.

The unscoped CI list took 860.0 s (1,087.8 CPU s; 21.91 GiB peak commit).
One Cargo invocation can overlap production and test compilers: the 18 GiB
external admission threshold is **not** a cap on aggregate compiler memory.
Both lists contained 8,304 distinct binary/name pairs. Accounting for the 18
relocations, the sets matched exactly, including all 301 gated cases.

With those artifacts warm, `test:inventory -Cases` checked eight identities
across three binaries and ran all eight successfully in 21.3 s end to end.
Cargo took 1.92 s for the list and 1.83 s for the run with no recompiled
units; Nextest execution took 5.225 s. This is **not** a full test run.

### Third pass: Surface text and intrinsic measurement

On this checkout, the first `surface-layout` run after extraction passed all
58 cases in the media library. The second run changed a real test, adding
negative-height, non-finite-width and oversized-height cases while retaining
the previous zero-size and negative-width checks. It compiled only the media
test harness. These are wall times, not isolated CPU benchmarks.

| Run | Wall (s) | Admission (s) | After admission (s) | Cargo (s) | Nextest (s) | Peak commit (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| First run, 58 passed | 312.1 | 203.3 | 108.8 | 77 | 10.177 | 1.44 |
| Test edit, 1 passed | 468.8 | 424.2 | 44.5 | 30.67 | 0.186 | 1.21 |

Both used three jobs. Almost all admission time was external compiler
pressure, not the mutex (7 and 14 ms). The second run **missed** the 60 s
end-to-end target. Releasing an idle mutex during admission prevents a
waiting host from blocking an eligible library; it does not create available
memory or bypass the threshold. The queue handoff has a separate two-thread
regression with a simulated 8 GiB reading, not a measured wall-time saving.

The same `test-capture,test-save` export harness went from 4,724 to 4,225
raw test names (including ignored). The exact difference was 295 private
JavaScript tests, 192 relay/Live tests, seven overflow tests, and five of
the 58 relocated cases. The other 53 were already out of scope. None were
added. The 15-case export regression took 588.5 s wall time (584.9 CPU s,
13.71 GiB peak commit, three jobs), of which the host harness compiled for
520.64 s and tests ran for 5.616 s. Another checkout started a compiler
after admission. This and the previous 1,618.7 s build are not a controlled
pair. Shared fixtures still compile, including helpers unused in this feature
combination; scoped host warnings increased from 222 to 232.

The actual CI tier was `full`. The unfiltered list again contained 8,304
distinct binary/name pairs. After changing only the expected 58 owners
from `otter-native` (6,278 → 6,220) to `otter-media` (448 → 506), the sets
matched exactly. The 445 non-ignored cases behind the new private gates
were still present. Unscoped host warning totals were unchanged.

The staged list took 928.8 s wall time, including 20.5 s waiting for
capacity (1,022.2 CPU s). Cargo reported 10m 59s preparing the library
harnesses, then 3m 58s building the regular library and remaining targets.
The host `--test` and ordinary compilations ran in different stages. Peak
process-tree commit fell from 21.91 to 16.36 GiB, but the earlier 860.0 s
list was **faster**. This is a memory tradeoff, not a guaranteed time saving;
it cannot serialize raw Cargo invocations started in another checkout.

With the same artifacts, `test:inventory -Cases` verified and ran 27 exact
cases across both packages (25 host, two media). All passed in 42.3 s wall
time including 3.616 s of test execution. No units recompiled. The preparation
freshness check alone took 6.84 s; do not stage a workspace run for an ordinary
library edit. Inventory membership is not a full-suite execution result.

### Interaction and local formula models

Windows x64, base `46cc83f9` plus the extraction, rustc 1.95.0 and Nextest
0.9.152. Single observations from the iteration meter, including shell startup
but not npm. Both edited-test probes used a warm library target. Neither built
`otter-native`. These are not paired before/after runs of a whole feature.

| Workload | Wall s | Cargo s | Result |
| --- | ---: | ---: | --- |
| Edit F4 and wheel assertions, `interaction` | 3.89 | 0.65 | 8 passed |
| Add missing-pixels fallback, `ocr-formula` | 13.89 | 9.70 | 14 passed |
| Multi-file extraction, staged workspace inventory | 492.94 | 361 for preparation alone | 8,391 distinct rows |
| Reuse that workspace, `-LocalChanges -Cases` | 13.56 | 1.83 across three commands | 41 passed in 5.16 s of execution |

The inventory matched all 8,388 old identities after mapping six host tests to
interaction and thirteen to media; three new regressions were added. The 41
cases include 19 host checks. Optional external OCR PNGs were not supplied.
This does not measure a fresh EXE, the whole suite or a manual desktop session.

### Selection, export and test-graph switching

The hover hook emits both a DLL and an rlib. The rlib does not get a distinct
filename for every feature combination. Switching between media/runtime tests
and host tests could therefore replace the hook and rebuild both host targets
without a Rust edit. Matching only the `windows` feature list still left a
second binding: `windows-implement` saw different `syn 2/default` settings.
Windows dev-dependencies now mirror the host's existing features and locked
`thiserror` macro edge. The normal/build trees were identical before and after
alignment. When the host changes, rerun `Test-NativeTestGraph.ps1` and remove
any pins no longer needed; do not add these to production dependencies.

Local probes, same machine. For the switch probe start with a built unscoped
workspace; use the four-library selector for `capture-model`, `pin-geometry`,
`export-split`, `export-naming`, `field-input` and `editor-model`. The path
fixture replaced only Git discovery; Nextest ran real tests. Then list the
workspace with the slim selector for the four extracted source files, without
editing in between. Compare exact rows, not just totals.

| Probe | Wall s | Evidence |
| --- | ---: | --- |
| Warm unscoped host, filter only, before extraction | 5.20 | 12 passed, Cargo 0.62 s |
| Selection, sizing and split edits in core | 21.53 | 27 passed |
| Naming edits in media including lower-level build | 31.59 | 4 passed |
| Inventory after structural edits | 515.00 | 8,391 → 8,395 distinct; 11 moved, 4 added, none lost |
| Return to slim inventory, Windows features alone aligned | 199.26 | Hook and host rebuilt; 6,408 rows |
| First switch after also aligning macro graph | 26.82 | Rebuilt media/runtime tests, not host |
| Warm four-library run → same slim inventory | 7.43 + 1.95 | 261 passed; identical 6,408 rows, no compilation |
| Actual mixed changes, full CI inventory plus exact cases | 24.99 | 40 passed across 3 binaries; not a full suite |

These switch timings exclude queue wait and are not cold-build or end-to-end
task forecasts. Structural changes and host edits still need their own gates.

## Frozen selection: edit-to-test probe

Start with `capture-model` for pure geometry. For a change to frozen input,
window bounds or key sampling, use `capture-native` first. Shared input changes
also need the realtime selector at integration time. Do not route a host change
through the library alone. All three Nextest profiles serialize `capture_` tests.

On this machine, a real edit to the host selector previously cost **199.35 s**
(193 s Cargo, 22 host tests). After extracting the Win32 controller, changing
its drag/nudge invalidation logic and running `capture-native -Timings` cost
**11.22 s** (7.59 s Cargo, 0.45 s Nextest, 5 tests, only `otter-media` rebuilt).
These are different feedback loops, not identical suites or a prediction for
an entire task. Reproduce by measuring an actual edit with
`scripts/measure-native-iteration.py test` and the focused script, not a warm
filter change. A library edit still invalidates downstream binaries; batch
changes before the required unscoped workspace inventory and host runs.

## Pin interaction: edit-to-test probe

The first `pin-native` run after extraction took 16.77 s (6 cases). Editing
production window measurements and wheel ownership handling and adding a
regression then took **10.72 s** including 6.61 s Cargo and 0.52 s Nextest
(7 passed; only `otter-media` recompiled). The unchanged `pin-edge` geometry
suite took 3.77 s (10 passed). These are local warm-cache samples, not a
same-suite speedup or an estimate for the whole task.

Use `pin-native` for the state transitions and message queue; it does not prove
window placement, tray restoration, compositor output or Live input suspension.
Batch those downstream checks on the unscoped host when the shared code is
stable. Keep the library cases in `win32-serial` via their `_window` module
names. Do not create a separate host feature for these controllers.

## Annotation input: edit-to-test probe

Use `annotation-input` first for shared drawing logic. On this checkout the first
run after extraction rebuilt media and runtime (37.69 s wall, 42 passed).
Moving optional redaction snap startup into runtime and adding regressions
then took **15.59 s** wall, including 11.11 s Cargo and 0.60 s Nextest
(44 passed; only runtime recompiled). These are local samples, not estimates
for the host or the complete suite.

The runtime cases exercise the editor directly without HWNDs. Test actual
pin and whiteboard routing, OCR cache invalidation and painting in the host.
For a structural move, verify both migrated cases under
`otter-runtime annotation_input::{redaction_snap,highlighter_snap}::tests`
using the exact inventory rows, not the old desktop names.

## Toolbar placement: edit-to-test probe

Use `npm run test:focused -- -Domain toolbar-placement` for placement rules.
The first extraction ran five cases in 6.70 s. A subsequent production edit
moving screen placement and DPI conversion into the same model took **5.02 s**
wall (0.86 s Cargo, 0.059 s execution, seven passed). Only `otter-interaction`
recompiled. This measures an edit with a warm toolchain, not a host rebuild.

For comparison, the structural move required an unscoped workspace inventory
and exact execution: 500.96 s wall (357.10 s library preparation, 124.47 s
list including the normal host build, 15.67 s run including freshness checks).
All 30 passed. The slim selector for the two placement files also listed all
30, without the three old host identities. This is a different workload, not
an A/B speedup; changing host wiring still pays the host compile cost.

The desktop still measures actual panels and monitor work areas, owns capture,
tracks the Z band and applies HWND moves. For existing integration behavior use
`-Flow toolbar`; for moved host tests go directly to `test:inventory` with the
same flow. This does not validate physical multi-monitor or high-DPI behavior.

## Session vectors: edit-to-test probe

Use `npm run test:focused -- -Domain session-vectors` for import, encoding,
layer order, cancellation and DPI round trips. This also covers the alpha and
path cases previously under `runtime_host_tests`. `test:changed` maps the 18
known source files to the same runtime slice; unknown paths require an explicit
choice. The host-only `save` domain does not run the migrated library cases.

On this Windows checkout, the initial extraction took 27.11 s for 44 cases.
After changing the writer's font callback boundary and moving the seven extra
round-trip cases, only `otter-runtime` recompiled: **18.99 s** wall, 13.62 s
Cargo, 0.97 s execution, 51 passed. The writer shares one implementation across
font callbacks; the cancellation check remains generic in point loops.

The structural change still required the unscoped CI inventory. That command
plus 39 migrated cases and 14 host regressions took 530.80 s (391.73 s library
preparation, 132.45 s list including host build, 3.54 s run). All 53 passed.
The slim selector for the migrated files also included those 53 and the full
runtime slice. These workloads are not an A/B comparison. Check real window
restoration, font measurement and file publication separately when relevant.

## UI text: resource edit probe

Use `npm run test:focused -- -Domain ui-text` for message or formatting changes.
`test:changed` recognizes the catalog modules, their build script and direct
`.ftl` files under `native/assets/locales/{en,zh-Hans}`. The library checks the
actual host source at test time; the host is not a build dependency. Changes
to shared resources still require full CI. Use `-Flow locale` when checking
existing host consumers, not as a second step on every translation edit.

On this Windows checkout the first run took 24.39 s. Temporarily changing the
Chinese save label triggered the expected exact assertion in 6.35 s. Restoring
the original bytes reran all 14 cases in **6.12 s** (1.39 s Cargo, 0.90 s
execution). Both edits recompiled only `otter-ui-text`. All six generated files
matched the previous host outputs byte for byte. The structural move required
a separate full workspace inventory and 36 exact tests (516.53 s wall); it
did not run the entire workspace suite or verify real desktop layout.

## Native menus: edit-to-failure probe

Use `npm run test:focused -- -Domain menu-layout` for the three media files
`native_menu_layout.rs`, `native_menu_panel_columns.rs` and `native_menu_scrollbar.rs`.
`test:changed` recognizes all three. Keep real panel, GDI measurement, UIA and
message tests in the host. The slim selector still includes the same host
`native_menu` cases as before, in addition to the media package.

Windows x64, rustc 1.95.0, six jobs, existing stable cache on `46cc83f9` with
pending edits. In `Layout::delete_rect` temporarily change the button size from
`self.row / 4` to `self.row / 5`. Select the two existing layout tests with
`test(/^native_menu::layout::tests::/)` in `host` before the move, and
`test(/^native_menu_layout::tests::(delete_button|three_cards)/)` in `menu-layout`
after it. Both runs failed the button width assertion and passed the card test.
Restore original bytes and check the hash before running the whole slice.

| Single observation | Admission s | Cargo | Nextest execution s | Wall s |
| --- | ---: | ---: | ---: | ---: |
| Instrumented host, two cases, expected failure | 0.134 | 7m 34s | 0.299 | 460.33 |
| First media run after extraction, seven cases | 0.107 | 21.92 s | 0.788 | 27.95 |
| Media, same defect and two cases | 0.098 | 7.61 s | 0.254 | 12.24 |
| Media, restored, seven cases | 0.096 | 8.88 s | 0.897 | 14.96 |

The host measurement used a process-local diagnostic wrapper to add
`-Ztime-passes` only to `otter_native --test`. No project flags or global
compiler settings changed. Of 453.22 s in rustc, name resolution took 113.86 s
(97.84 s computing effective visibility), type checking 68.37 s, MIR borrow
checking 66.38 s, and `codegen_crate` 121.93 s (including 43.06 s walking
monomorphizations and 52.27 s generating LLVM IR). `run_linker` took 6.03 s.
Do not add nested or overlapping timers, including LLVM passes. Available RAM
fell below 2 GiB during the host run. These are diagnostic observations, not
a controlled speedup ratio. The faster path avoids building the host entirely;
it does not make a host edit or workspace inventory a seconds-long operation.

For the move, `npm run test:inventory -- -LocalChanges -Flow menu` selected
the full CI list and ran all 24 requested cases (7 media, 17 host). The
603.04 s wall time included 0.106 s admission, 455.46 s preparing library
harnesses, 139.37 s building downstream targets and listing, and a 4.83 s
run step (2.79 s test execution). This was not a full test run.

## Desktop imports and host compile time

When a desktop module feeds many `use super::*` children, prefer
`crate::desktop::foundation::*` for common Win32 types and import specialized
`windows::Win32::Foundation` names explicitly at their owners. The private
list in `native/src/desktop/mod.rs` replaces the full Foundation glob at 32
roots, including `application` and `surface_window`. It does not wrap calls,
change Windows features or hide tests behind a new build configuration.

To isolate the cost, a temporary metadata-only probe modeled 192 modules
from the application tree, with the same `HWND` reference and unchanged
`WindowsAndMessaging::*` in both builds. With rustc 1.95.0 and the same
windows 0.60.0 metadata, replacing `Foundation::*` with 22 explicit names
reduced `compute_effective_visibilities` from 2.62 s to 0.43 s. This is a
synthetic comparison, not a host benchmark. In a separate compile probe,
omitting `HWND` from a temporary copy of the desktop list failed at the real
`composition_live_pointer_tracking.rs` parameter (E0425, 0.73 s); the intact
list passed in 0.26 s. No production source was changed for that negative test.

The first unscoped `npm run test:focused -- -Domain host -Timings` rebuild with
the narrower imports used the same process-local rustc timer as the menu
probe above. Results are seconds except for peak job commit:

| Measurement | Earlier menu probe | Desktop import edit |
| --- | ---: | ---: |
| Admission (mutex + capacity) | 0.134 | 0.081 |
| Name resolution | 113.86 | 47.41 |
| ↳ effective visibility | 97.84 | 41.19 |
| Type checking | 68.37 | 46.40 |
| MIR borrow checking | 66.38 | 53.90 |
| Code generation | 121.93 | 112.80 |
| ↳ monomorphization graph walk | 43.06 | 32.63 |
| Linker | 6.03 | 5.62 |
| rustc total | 453.22 | 323.91 |
| Peak job commit (GiB) | 13.51 | 11.28 |
| End to end | 460.33 | 330.81 |

The earlier probe ran two menu tests with an intentional failure; this one
ran ten desktop tests (all passed, 2.55 s). The source, incremental state and
memory pressure differed. Do not attribute the entire wall-time difference
to imports, add nested timers, or use either result as a full-suite gate.

The non-test library build exposed an unused `WAIT_OBJECT_0` import. After
restricting that re-export to `cfg(test)`, a warm `cargo build -p otter-native
--lib` took 43.95 s. Switching back to the unscoped host rebuilt three other
packages as well: 154.17 s end to end (0.12 s admission, 136.91 s host rustc,
five additional tests passed in 0.65 s). In that small edit, expansion took
20.34 s and resolution 54.00 s (46.55 s visibility), compared with 0.77 s
type checking, 0.53 s MIR borrow checking, 11.31 s code generation and 10.06 s
linking. This is not a sub-minute host test path. Profile the remaining wide
imports before changing linker settings or splitting another test target.

### Follow-up: choosing the next imports

On a 192-module metadata-only tree with a shared `HWND` reference, replacing
one Windows glob at a time gave these effective-visibility timings:

| Namespace | Full glob | Explicit subset | Names in subset |
| --- | ---: | ---: | ---: |
| WindowsAndMessaging | 0.409 s | 0.034 s | 277 |
| Gdi | 0.354 s | 0.010 s | 35 |
| Foundation | 2.475 s | 0.009 s | 22 |

Reuse the small desktop Foundation list instead of maintaining hundreds of
message names. The next 21 roots each reached at least nine source files via
parent globs, stopping at a new Foundation glob. Keep specialized constants
like `E_BOUNDS` local. In a second synthetic probe modeled on these roots
(278 module instances, same messaging and GDI imports), the visibility pass
took 6.66–6.93 s with full imports versus 1.54–1.59 s with the desktop list.

The actual unscoped import edit ran 20 host cases in 197.70 s: 0.10 s admission,
174.75 s host rustc and 16.97 s test execution. Resolution took 54.12 s (43.92 s
visibility), type checking 6.35 s, MIR borrow checking 2.01 s, code generation
27.79 s (4.87 s monomorphization walk), linker 12.19 s. This did **not** show
an end-to-end win over the previous smaller edit. Prefer a library test for
pure logic rather than extrapolating synthetic gains to the whole host.

### Pin settings: edit and work-area checks

Run `npm run test:focused -- -Domain pin-geometry` for DPI rounding, short-side
input limits, invalid or unchanged dimensions and panel placement. The numeric
field and command handler use the same `Dimension`. Keep actual control updates,
history and window movement in the desktop tests.

Probe `pin_settings_geometry::checked_place` by temporarily rejecting equality
on width (`>=` instead of `>`). The new exact-fit test failed with `None` on a
160 × 60 work area; the dimension test passed. That run took 33.39 s with three
build jobs (1.26 s admission, 26.50 s Cargo). Restoring `>` passed the entire
11-case domain: 120.45 s wall time, including 102.24 s waiting for the build
lane and external compiler capacity. The remaining 18.21 s included 11.73 s
Cargo and 0.77 s test execution. Neither run compiled the desktop.

After wiring the desktop, `test:inventory -- -LocalChanges -Cases ...` used
the full workspace CI list and verified 12 exact rows (two new core tests,
ten host tests), all of which passed. Of 503.61 s elapsed, admission was
0.10 s, library preparation 358.48 s, downstream build/list 113.23 s and the
run step 28.17 s (25.70 s test execution). Another project started heavy
compilation after admission. This is not an isolated benchmark or full run.

## Phase 0: host glob convergence, scoped test gating and tiered admission

Windows x64, 6 cores / 12 threads, 32 GiB, rustc 1.95.0, Nextest 0.9.152,
baseline commit `121dbbee` (version `a` checkpoint), quiet machine (zero external
compilers, 6 build jobs). All edits used the same 1-line `preferences_scroll.rs`
`black_box(pos)` probe.

Changes applied in Phase 0:
- Converged 1,015 remaining `windows::Win32::...::*` glob imports across 552
  `otter-native` files (`Foundation`, `WindowsAndMessaging`, `Gdi`, `Shell`,
  `Controls`, `Direct3D11`, `Accessibility`, `FileSystem`, `HiDpi`), routing
  high-fanout roots through curated subsets in `native/src/win_prelude.rs`.
- Added `scoped-tests` feature gates to 341 private, fixture-free test module
  declarations in `otter-native` while keeping default unscoped builds and CI
  discovery at all 6,409 `otter-native` lib tests (zero tests removed).
- Added `[profile.dev-instant]` `opt-level = 0, codegen-units = 256` overrides
  for `otter-updater`, `otter-interaction`, and `otter-ui-text`; extended
  `FocusedDomains.ps1` with 11 pure subcrate slices (`updater-client`,
  `long-capture`, `inpaint-core`, `record-*`, `anim-*`, `translation-model`,
  `palette-contrast`, `pin-layers`); upgraded `BuildLane.ps1` to aggregate
  multi-process compiler private memory (`>= 4 GiB` aggregate or `>= 3 GiB`
  single process) with 3-tier headroom (`Light` 3 GiB, `Medium` 8 GiB,
  `HeavyHost` 18 GiB).

| Quiet probe (6 jobs, 0 external compilers) | Baseline (`121dbbee`) | Phase 0 | Delta |
| --- | ---: | ---: | --- |
| `dev-instant` `ui` peak commit | 5.48 GiB | **3.75 GiB** | **-31.6% (-1.73 GiB)** |
| `dev-instant` `ui` wall (FE / CG) | 37.51 s (24.2 / 8.5 s) | 46.47 s (24.7 / 13.8 s) | +8.96 s (FE flat; 0 new warnings: 71) |
| Unscoped `-Domain host` warm peak commit | 11.80 GiB | **7.62 GiB** | **-35.4% (-4.18 GiB)** |
| Unscoped `-Domain host` warm wall | 135.81 s (Cargo 132 s) | 134.14 s (Cargo 126 s) | -1.67 s (6,409 tests intact; warnings 33 → 32) |
| Scoped `-Domain export` compiled tests | 4,225 (prior record) | **2,564** | **-39.3% (-1,661 tests)** |
| Scoped `-Domain export` warm 1-line edit wall | 279.4 s (prior) / 135.8 s (host) | **72.89 s** (Cargo 68 s) | **-46.3% vs host** |
| Scoped `-Domain export` warm peak commit | 14.27 GiB (prior) / 11.80 GiB (host) | **5.49 GiB** | **-53.5% vs host** |

Key finding: Phase 0 cut host compiler peak memory by **31.6%–53.5%** and cut
scoped `-Domain export` warm edit time to **72.89 s**, while confirming that
unscoped host wall time (134 s) and `dev-instant` frontend time (24.7 s) remain
bound by `otter-native`'s raw 3,665-file crate size and require Phase 1–2 crate
extraction to drop further.

## Phase 1: non-desktop crate extraction (`otter-session-store`, `otter-surface-engine`, `otter-relay-loom`)

Same Windows x64 machine (6 cores / 12 threads, 32 GiB, rustc 1.95.0, Nextest
0.9.152), quiet machine (zero external compilers, 6 build jobs), comparing
Baseline (`121dbbee`) → Phase 0 (`15c047eb`) → Phase 1 using the same 1-line
`preferences_scroll.rs` `black_box(pos)` probe (plus a 1-line `session_write.rs`
probe inside `otter-session-store`).

Changes applied in Phase 1:
- Extracted pure WIC decoding (`image_decode_core`, `image_thumbnail`) into
  `otter-media` so `otter-session-store` and `otter-surface-engine` compile as
  parallel siblings without depending on each other.
- Extracted 3 non-desktop workspace crates (`native/src` reduced from 3,665 to
  2,742 `.rs` files, -923 files / -25.2%):
  - `otter-session-store` (160 `.rs` files, 336 active tests): session
    documents/assets/crops/windows/art/capture/history/clipboard/settings and
    projection snapshots/edit journals.
  - `otter-surface-engine` (249 `.rs` files + 30 JS modules, 541 active tests):
    Surface presentation/layout/paint/scroll, software DIB, image decode
    extensions, QuickJS (`rquickjs`), SVG, WebP and ANGLE shader workers.
  - `otter-relay-loom` (530 `.rs` files, 896 active tests): Live Relay
    HTTP/WSS, Loom bridge/compute/MCP/locale/shortcut/pin-interaction, Art
    execution/cache, Device pairing/leases, Projection delivery/account,
    barcode decoding, AI flow and non-desktop Tile runtimes.
- Aligned `[profile.release.package.*]` (`opt-level = "z"`),
  `[profile.dev-instant.package.*]` (`opt-level = 0, codegen-units = 256`),
  `workspace-subcrates.json`, `FocusedDomains.ps1`, `ci_test_tier.py`,
  `Test-NativeTestGraph.ps1` (all 5 hover-hook-dependent subcrates),
  `ui_text_source_tests.rs`, and `scripts/dev/test-flows/locale.txt`.
- Verified full CI workspace inventory: 8,421 active tests across 11 crates
  (0 lost tests, 0 duplicate paths); `otter-native` lib tests reduced from
  6,409 to 4,564 (4,418 active + 146 ignored, -28.8%).

| Quiet probe (6 jobs, 0 external compilers) | Baseline (`121dbbee`) | Phase 0 (`15c047eb`) | Phase 1 | Phase 1 vs Baseline |
| --- | ---: | ---: | ---: | --- |
| `dev-instant` `ui` peak commit | 5.48 GiB | 3.75 GiB | **2.99 GiB** | **-45.4% (-2.49 GiB)** |
| `dev-instant` `ui` wall (FE / CG) | 37.51 s (24.2 / 8.5 s) | 46.47 s (24.7 / 13.8 s) | **35.58 s** (**15.58** / 11.83 s; Cargo 30.89 s) | **-5.1% wall (-35.6% FE)** |
| Unscoped `-Domain host` warm peak commit | 11.80 GiB | 7.62 GiB | **6.10 GiB** | **-48.3% (-5.70 GiB)** |
| Unscoped `-Domain host` warm wall (Cargo) | 135.81 s (132 s) | 134.14 s (126 s) | **106.29 s** (Cargo **101 s**) | **-21.7% (-29.52 s)** |
| `otter-native` lib tests / warnings | 6,409 / 33 | 6,409 / 32 | **4,564** (4,418 active) / **23** | **-28.8% tests / -30.3% warn** |
| Scoped `-Domain export` compiled tests | 4,225 (prior) | 2,564 | **1,918** | **-54.6% vs prior** |
| Scoped `-Domain export` warm 1-line edit wall | 135.8 s (host) / 279.4 s (prior) | 72.89 s (Cargo 68 s) | **49.46 s** (Cargo **45.16 s**) | **-63.6% vs host** |
| Scoped `-Domain export` warm peak commit | 11.80 GiB (host) / 14.27 GiB (prior) | 5.49 GiB | **4.25 GiB** | **-64.0% vs host** |
| Isolated `otter-session-store` warm 1-line edit | 135.81 s / 11.80 GiB (in host) | 134.14 s / 7.62 GiB (in host) | **14.16 s** (Cargo **5.83 s**) / **1.15 GiB** | **-89.6% wall / -90.3% mem** |

## Phase 2: desktop UI crate extraction (`otter-desktop-kit`, `otter-render-surface`, `otter-preferences-ui`, `otter-surface-ui`)

Same Windows x64 machine (6 cores / 12 threads, 32 GiB, rustc 1.95.0, Nextest
0.9.152), quiet machine (zero external compilers, 6 build jobs), comparing
Baseline (`121dbbee`) → Phase 0 (`15c047eb`) → Phase 1 (`5d542702`) → Phase 2.
`preferences_scroll.rs` (`ui` probe) now lives in `otter-preferences-ui`, while
host-side probes (`ocr`, unscoped `-Domain host`, scoped `-Domain export`) use
the documented 1-line `local_ocr_offline.rs` `black_box(&*doc)` probe inside
remaining `native/src/desktop/`.

Changes applied in Phase 2:
- Moved pure `watermark_settings` into `otter-core` and `loom_execution_signal`
  into `otter-media` to keep the 4 new UI crates completely cycle-free.
- Extracted 4 Windows desktop UI workspace crates (`native/src` reduced from
  3,665 at Baseline → 2,742 in Phase 1 → **2,233 `.rs` files**, -39.1% vs
  Baseline / -509 files in Phase 2):
  - `otter-desktop-kit` (113 `.rs` files, 160 active tests): `win_prelude`,
    `native_menu` (54 files), buffered paint, chrome skin, clipboard base/DIB/text,
    color picker, D2D DC, dialog controls, file/folder dialogs, apartments,
    modal message/shell/slider, private test desktops, render frame, session end,
    strip/modeless theme and tool panel font.
  - `otter-render-surface` (38 `.rs` files, 49 active tests): DirectComposition,
    D3D11/D3D12/software surfaces, composition retirement/present status,
    click-through styles, render/ruler surfaces and window visibility.
  - `otter-preferences-ui` (57 `.rs` files, 38 active tests): Direct2D
    Preferences window/sheets, Beautify/Watermark modals (via `WatermarkContext`
    trait) and blind watermark detector.
  - `otter-surface-ui` (317 `.rs` files, 511 active tests): Surface windows,
    native embedded controls, Tile windows/terminal and Surface batch/recovery
    runtimes.
- Embedded `native/windows.manifest` (ComCtl32 v6) in each new UI crate's
  `build.rs`, registered all 4 crates in `nextest.toml` `win32-serial`,
  `[profile.release.package.*]` (`opt-level = "z"`),
  `[profile.dev-instant.package.*]` (`opt-level = 0, codegen-units = 256`),
  `workspace-subcrates.json`, `FocusedDomains.ps1`, `ci_test_tier.py`,
  `Test-NativeTestGraph.ps1` (all 9 hover-hook-dependent subcrates),
  `ui_text_source_tests.rs`, and `test-flows/{menu,locale,pin-settings}.txt`.
- Verified full CI workspace inventory: **8,421 active tests** across 15 crates
  (exact 1:1 match vs Phase 1, 0 missing, 0 duplicates); `otter-native` lib
  tests reduced from 6,409 (Baseline) → 4,564 (Phase 1) → **3,766** (3,660
  active + 106 ignored, **-41.2%** vs Baseline).

| Quiet probe (6 jobs, 0 external compilers) | Baseline (`121dbbee`) | Phase 0 (`15c047eb`) | Phase 1 (`5d542702`) | Phase 2 | Phase 2 vs Baseline |
| --- | ---: | ---: | ---: | ---: | --- |
| `dev-instant` `ui` (`preferences_scroll.rs`) wall | 37.51 s | 46.47 s | 35.58 s | **22.25 s** (Cargo **18.70 s**) | **-40.7% (-15.26 s)** |
| `dev-instant` `ui` peak commit | 5.48 GiB | 3.75 GiB | 2.99 GiB | **2.45 GiB** | **-55.3% (-3.03 GiB)** |
| `dev-instant` `ocr` (remaining host `local_ocr_offline.rs`) wall / peak | 37.51 s / 5.48 GiB | 46.47 s / 3.75 GiB | 35.58 s / 2.99 GiB | **27.73 s** (Cargo 23.98 s; FE **12.12 s**) / **2.61 GiB** | **-26.1% wall / -52.4% mem** |
| Unscoped `-Domain host` warm wall (Cargo) | 135.81 s (132 s) | 134.14 s (126 s) | 106.29 s (101 s) | **83.14 s** (Cargo **78 s**) | **-38.8% (-52.67 s)** |
| Unscoped `-Domain host` warm peak commit | 11.80 GiB | 7.62 GiB | 6.10 GiB | **5.41 GiB** | **-54.2% (-6.39 GiB)** |
| `otter-native` lib tests (active) | 6,409 (~6,263) | 6,409 (~6,263) | 4,564 (4,418) | **3,766 (3,660)** | **-41.2% total** |
| Scoped `-Domain export` compiled tests | 4,225 (prior) | 2,564 | 1,918 | **1,717** | **-59.4% vs prior** |
| Scoped `-Domain export` warm 1-line edit wall | 135.8 s (host) | 72.89 s (Cargo 68 s) | 49.46 s (Cargo 45.16 s) | **42.52 s** (Cargo **38.36 s**) | **-68.7% vs host** |
| Scoped `-Domain export` warm peak commit | 11.80 GiB (host) | 5.49 GiB | 4.25 GiB | **3.83 GiB** | **-67.5% vs host** |
| Isolated `-Domain preferences-ui` warm 1-line edit | 135.81 s / 11.80 GiB (in host) | 134.14 s / 7.62 GiB (in host) | 106.29 s / 6.10 GiB (in host) | **Cargo 9.41 s** (wall 44.68 s incl. 33 D2D tests / 31.14 s) / **1.85 GiB** | **-92.9% Cargo / -84.3% mem** |
| Isolated `-Domain surface-ui` warm 1-line edit | 135.81 s / 11.80 GiB (in host) | 134.14 s / 7.62 GiB (in host) | 106.29 s / 6.10 GiB (in host) | **14.77 s** (Cargo **8.01 s**, 17 tests / 2.79 s) / **1.57 GiB** | **-89.1% wall / -86.7% mem** |

## Phase 3: remaining UI crate extraction (`otter-relay-ui`, `otter-capture-ui`, `otter-record-ui`) & `BuildLane` retuning

Same Windows x64 machine (6 cores / 12 threads, 32 GiB, rustc 1.95.0, Nextest
0.9.152), quiet machine (zero external compilers, 6 build jobs), comparing
Baseline (`121dbbee`) → Phase 0 (`15c047eb`) → Phase 1 (`5d542702`) → Phase 2
(`458ae0a3`) → Phase 3.

Changes applied in Phase 3:
- Relocated 22 host-free Surface/Tile relay test files (**76 active tests**) from
  `native/src/host_relay_tests.rs` into `otter-surface-ui` (511 → **587** active
  tests).
- Promoted pure shared Win32 helpers into `otter-desktop-kit` (`unit_id`,
  `window_input_event`, `clipboard_text::copy_color`, `clipboard_files`,
  `shell_path`, `preview_dib`, and generic `export_archive_{directory,file}`;
  113 → **120** `.rs` files, 160 → **162** active tests).
- Extracted 3 additional Windows desktop UI workspace crates (`native/src`
  reduced from 3,665 at Baseline → 2,742 in Phase 1 → 2,233 in Phase 2 →
  **2,033 `.rs` files**, **-44.5%** vs Baseline / -200 files in Phase 3):
  - `otter-relay-ui` (58 `.rs` files, 110 active tests): `composition_relay*`,
    `composition_projection_inbox` and 9 relocated relay/surface runtime host
    test files, using `TriggerDialogs` hook injection.
  - `otter-capture-ui` (53 `.rs` files, 90 active tests): capture acquisition,
    region/boolean selector, loupe HUD, wait dialogs, clean window capture,
    naming metadata, crop and `capture_dynamic`/`capture_job`, using
    `install_copy_region` hook injection (updating `capture_uia_probe` test
    worker entry to its crate-local path).
  - `otter-record-ui` (70 `.rs` files, 78 active tests): recording HUD,
    countdown/frame/webcam overlays, burn-in hooks, export studio dialog, codecs,
    delivery and direct-save toast, using `RecordHooks` injection while keeping
    thin `State`-coupled `record_entry.rs`, `record_hud_session.rs` and
    `record_export_studio.rs` in the host.
- Wired all 3 new crates across `native/Cargo.toml`, `native/.config/nextest.toml`
  (`win32-serial`), `ui_text_source_tests.rs`, `local-fast-cargo.toml`,
  `workspace-subcrates.json`, `FocusedDomains.ps1`, `test-native-focused.ps1`,
  `run-native-workspace.ps1`, `Test-NativeFocused.ps1`, `Test-NativeTestGraph.ps1`
  (all 12 hover-hook-dependent subcrates), `ci_test_tier.py` and
  `test_ci_test_tier.py`.
- Retuned `scripts/dev/BuildLane.ps1` `HeavyHost` headroom threshold from
  **18 GiB → 12 GiB** (still >2.3× above the measured 5.09 GiB quiet host peak)
  and updated `scripts/tests/Test-BuildLane.ps1`.
- Verified full CI workspace inventory: **8,421 active tests** across 18 crates
  (exact 1:1 reconciliation vs Phase 2, 0 missing, 0 duplicates); `otter-native`
  lib tests reduced from 6,409 (Baseline) → 4,564 (Phase 1) → 3,766 (Phase 2) →
  **3,408** (3,304 active + 104 ignored, **-46.8%** vs Baseline).
- Verified `effective-code-lines.mjs --mode strict`: 5,129 files, **0** files
  >500 effective lines (`>1500=0, 701-1500=0, 501-700=0`).

| Quiet probe (6 jobs, 0 external compilers) | Baseline (`121dbbee`) | Phase 0 (`15c047eb`) | Phase 1 (`5d542702`) | Phase 2 (`458ae0a3`) | Phase 3 | Phase 3 vs Baseline |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `dev-instant` `ui` (`preferences_scroll.rs`) wall | 37.51 s | 46.47 s | 35.58 s | 22.25 s | **17.52 s** (Cargo **14.58 s**) | **-53.3% (-19.99 s)** |
| `dev-instant` `ui` peak commit | 5.48 GiB | 3.75 GiB | 2.99 GiB | 2.45 GiB | **2.32 GiB** | **-57.7% (-3.16 GiB)** |
| `dev-instant` `ocr` (`local_ocr_offline.rs` in host) wall / peak | 37.51 s / 5.48 GiB | 46.47 s / 3.75 GiB | 35.58 s / 2.99 GiB | 27.73 s / 2.61 GiB | **23.95 s** (Cargo **20.60 s**) / **2.40 GiB** | **-36.2% wall / -56.2% mem** |
| Unscoped `-Domain host` warm wall (Cargo) | 135.81 s (132 s) | 134.14 s (126 s) | 106.29 s (101 s) | 83.14 s (78 s) | **67.41 s** (Cargo **62 s**) | **-50.4% (-68.40 s)** |
| Unscoped `-Domain host` warm peak commit | 11.80 GiB | 7.62 GiB | 6.10 GiB | 5.41 GiB | **5.09 GiB** | **-56.9% (-6.71 GiB)** |
| `otter-native` lib tests (active) | 6,409 (~6,263) | 6,409 (~6,263) | 4,564 (4,418) | 3,766 (3,660) | **3,408 (3,304)** | **-46.8% total** |
| Scoped `-Domain export` compiled tests | 4,225 (prior) | 2,564 | 1,918 | 1,717 | **1,546** | **-63.4% vs prior** |
| Scoped `-Domain export` warm 1-line edit wall | 135.8 s (host) | 72.89 s (Cargo 68 s) | 49.46 s (Cargo 45.16 s) | 42.52 s (Cargo 38.36 s) | **36.95 s** (Cargo **32.22 s**) | **-72.8% vs host** |
| Scoped `-Domain export` warm peak commit | 11.80 GiB (host) | 5.49 GiB | 4.25 GiB | 3.83 GiB | **3.53 GiB** | **-70.1% vs host** |
| Isolated `-Domain capture-ui` warm 1-line edit | 135.81 s / 11.80 GiB (in host) | 134.14 s / 7.62 GiB (in host) | 106.29 s / 6.10 GiB (in host) | 83.14 s / 5.41 GiB (in host) | **13.51 s** (Cargo **9.02 s**, 5 tests / 0.33 s) / **1.16 GiB** | **-90.1% wall / -90.2% mem** |
| Isolated `-Domain relay-ui` warm 1-line edit | 135.81 s / 11.80 GiB (in host) | 134.14 s / 7.62 GiB (in host) | 106.29 s / 6.10 GiB (in host) | 83.14 s / 5.41 GiB (in host) | **10.57 s** (Cargo **4.71 s**, 17 tests / 2.02 s) / **1.26 GiB** | **-92.2% wall / -89.3% mem** |
| Isolated `-Domain record-ui` warm 1-line edit | 135.81 s / 11.80 GiB (in host) | 134.14 s / 7.62 GiB (in host) | 106.29 s / 6.10 GiB (in host) | 83.14 s / 5.41 GiB (in host) | **10.37 s** (Cargo **6.69 s**, 1 test / 0.24 s) / **1.21 GiB** | **-92.4% wall / -89.7% mem** |

## Phase 4: sharing host code across test callbacks

An incremental change to one toast duration rebuilt just one host object, yet
the unscoped test binary still linked hundreds of MiB of host objects. A separate
`-Ztime-passes` diagnostic and a symbol census showed why: each test's configuration
closure specialized the authorization/projection or remote Live call tree again.
Keep generic convenience methods thin. Borrow a `ConfigLookup` at the entry to
each shared implementation; do not cache configuration, change poll order or
replace the individual tests with a common stub.

With the normal compiler flags, the host test incremental directory went from
390.4 to 246.7 MiB of `.o` files and from 209,475 to 132,842 defined `T` symbols
(`llvm-nm --defined-only`). The linked test EXE went from 164.5 to 117.9 MiB.
These are test artifacts, not the size of the shipping EXE.

Probe on `b8333af2` plus the pending review fixes, rustc 1.95.0, Windows x64,
six jobs, warm incremental caches. In `desktop/modal_message_host.rs`, change
`Some(5000)` to `Some(5500)` and back. Measure `dev-instant` and separately
`-Domain host -Timings -Filter 'test(=desktop::modal_message::startup_routes_first_ownerless_kit_notice_without_a_host_dialog)'`
with the meter above. Each measured build rewrote one host object. Exclude
overlapping compilers and reduced job counts; the two retained host directions
after the change came from separate runs. Link time is the observed `lld-link`
process lifetime, already included in wall time.

| Unscoped host probe (edit / restore) | Before | Shared callback |
| --- | ---: | ---: |
| End to end, seconds | 47.53 / 36.18 | 31.92 / 32.28 |
| Cargo, seconds | 44.13 / 32.93 | 28.73 / 28.14 |
| Link, seconds | 6.40 / 3.44 | 3.38 / 2.22 |
| Peak job commit, GiB | 4.72 / 4.67 | 4.26 / 4.26 |

Do not extrapolate to the hand-test EXE: `dev-instant` took 14.75–14.83 s
before (two samples) and 14.12–22.95 s after (five samples, including after
heavy memory pressure). Production uses one lookup rather than hundreds of
test closures. No reliable EXE speedup was observed. A separate run spent
351.71 s waiting for memory versus 39.62 s in Cargo; keep admission separate
from compile time. No build flags, test gates or serial groups changed here.

## Phase 5: Nextest resource groups

Audit with `cargo nextest show-config test-groups --show-default` against the
same workspace binaries and `native/.config/nextest.toml` for `default`, `ci`
and `headless`. They share the ordered default overrides. The first matching
group wins; a profile-specific override would take precedence. Keep one process
per test. Do not infer isolation from a process-local mutex or a test name.

- `@global`: synthetic capture buffers, pure layout and wire data, in-memory
  DIB/DataPackage and fake history providers, GUID-private storage, and offscreen
  `desktop::export` rendering. This does **not** include `desktop::export_job`
  dialogs, system clipboard publication or live capture.
- `private-auth` (three slots within the normal thread budget): direct tests
  with hidden, owned HWNDs, private profiles and ephemeral loopback listeners.
  Do not add visible or focus-sensitive fixtures here. Nested `receive_owner`
  suites such as `visible` and `display_recovery` stay serialized.
- Keep real desktop interactions, integration, layer transfer and WARP recovery
  in `win32-serial` (one slot). Check each new exception in the actual inventory
  and keep a neighboring shared-resource case as a negative control.

Windows x64, `b8333af2` plus pending changes, Nextest 0.9.152. Freeze the union
of the two parallel override filters as one `-E` expression **before** comparing
configs. Reuse `--cargo-metadata` and `--binaries-metadata` for both runs with
`--profile default --no-tests=fail --status-level pass`. Compare `(binary_id,
test name)` and pass multiplicity, not just counts. Of 508 cases, 472 moved to
the general pool, 34 to `private-auth` and two were already parallel.

| Same 508 cases, six threads | Before | After |
| --- | ---: | ---: |
| Nextest execution | 236.054 s | 58.043 s |
| Wall time including load sampling, excluding admission and inventory | 237.779 s | 59.559 s |
| Passed exactly once | 508 | 508 |

This is a targeted local comparison with varying background compiler load, not
a workspace or CI speedup estimate. The default/CI inventory stayed at 8,422
active and 357 ignored; `win32-serial` went from 5,288 to 4,782 active cases.
As a separate isolation check, the local four-thread `ci` profile ran the same
508 alongside all 13 `native_protocol::tests::layer_transfer::` cases. All 521
passed once (70.339 s execution); the 13 remained in the single-slot group.

## Phase 6: projection, Surface and Tile isolation

Compared the Phase 5 inventory across all 16 serial harnesses. The four priority
modules accounted for 1,544 of 4,782 active serial cases. In the two measured
batches, the 105 Application cases accounted for 281.133 s of summed baseline
test times, versus 14.116 s for 127 JavaScript worker cases. Counts alone would
have prioritized the wrong bottleneck.

| Active serial cases | Before | After | Newly parallel work |
| --- | ---: | ---: | --- |
| `desktop::application` | 1,038 | 936 | 102 hidden projection sender/receiver fixtures share the existing three `private-auth` slots |
| `surface_window` | 276 | 255 | 21 hidden EDIT cases, including injected paste and thread-local keyboard state with restoration |
| `tile_window` | 103 | 86 | 17 offscreen pixels, scroll state and identification renders |
| `surface_javascript_worker` | 127 | 0 | QuickJS engine and private-argument parsing, not the child entry points or profiling fixtures |

The latter three use the normal global pool. Do not promote the parent window
modules: `switch_tests` and Number `filter` include focus changes, `reattach`
can present after checkpoint, and Tile presentation touches real Z-order. All
25 switch, filter and direct reattach controls stayed in the timed comparison.
No other active case moved. The three profiles retained their original sets
(8,422 default/CI, 8,371 headless); all 357 ignored CI group assignments also
matched. This is a group inventory check, not full workspace execution.

Same checkout, binaries, metadata and timing method as Phase 5. Freeze the
selected names before switching configs: the first batch contains the new
engine, Tile and direct projection cases plus the 25 controls. The second
contains the hidden EDIT cases and nested sender `groups` and `source` cases.
Each `(binary_id, test name)` passed exactly once on each side of the comparison.

| Default, six threads | Before | After |
| --- | ---: | ---: |
| First 245, Nextest execution | 227.194 s | 69.715 s |
| Additional 47, Nextest execution | 75.455 s | 28.173 s |
| Sum of both executions | 302.649 s | 97.888 s |
| Sum of both wall times, excluding admission and inventory | 304.821 s | 100.122 s |

An earlier parallel trial was **not** clean (244/245): the abandonment cancel
fixture returned `Write` from `bind_and_save` in `device_pairing_http_tests.rs`
before projection began. The GUID-private store did not retain the OS cause.
No retries or timeout changes were added. Five stress iterations of 19 cases
including that failure passed (95/95); the underlying write failure remains
unexplained. A separate local four-thread `ci` run combined the 292 with the
previous 34 private cases and 13 serial layer transfers (339/339, 125.911 s).

## Phase 7: Application image fetches, checkpoints and saves

The four priority modules accounted for 308 of 936 serial Application tests.
The direct Remote Live resource and `attach_images` cases alone took 51.71 s
summed across eight tests. On this Windows host `localhost` preferred `::1`;
the IPv4-only peer cost a failed two-second connection per resolved request.
For this Surface fixture only, bind the first resolved loopback on an OS-assigned
port. Keep the actual `localhost` origin, SNI, trust checks, subsequent Config
resolution, real TLS peer, request assertions and all deadlines. Do not change
production address order or replace the general IPv4 listener fixture. With
the old groups those same eight cases took 3.164 s after the fixture change.

| Active serial cases | Before | After | Boundary |
| --- | ---: | ---: | --- |
| `remote_live` | 84 | 67 | Hidden image polls only, shared `private-auth`; Forms and JS can show windows |
| `workspace_checkpoint` | 68 | 17 | GUID profiles and hidden HWNDs, same three slots; no text-card focus, geometry or crash probes |
| `live` | 97 | 78 | Private message queues, worker shutdown, CPU save and journals; keep WARP, interactive and recovery fixtures serial |
| `save_snapshot` | 59 | 0 | WIC, in-process caches, isolated session files and workers; not ignored 4K performance fixtures |

The last two rows use the normal pool. The three profile inventories changed
only these 146 assignments (936 to 790 in Application, 4,515 to 4,369 in
default/CI overall). No change to any of the 357 ignored CI assignments.

| Default, six threads | Before | New fixture, old groups | New fixture and groups |
| --- | ---: | ---: | ---: |
| Main 178, Nextest execution | 135.072 s | 51.337 s | 13.988 s |
| Extra 10 (`surface_journal` and `extensions`) | 1.166 s | — | 0.386 s |
| Both runs, wall time excluding admission and list | 138.412 s | — | 16.209 s |

Both batches matched by binary ID and exact test name, one pass each, including
42 still-serial controls. The first baseline overlapped unrelated compiler
activity. The last two main measurements used the same rebuilt binaries and
no compiler at either endpoint; the group-only reduction was 72.8%. These are
targeted measurements, not a workspace-wide speedup or real-desktop acceptance.
The local four-thread `ci` profile ran both batches with 46 controls including
the previous abandonment failure, DNS, TLS, identity and serial layer transfers
(234/234 in 30.520 s).

The Phase 6 `Write` was downstream of the store lock and freshness checks.
Holding a reader without delete sharing reproduced `Write` at `MoveFileExW`
(`stage=replace hresult=0x80070005` here), preserving both the loaded and
stored identity and reclaiming staging. The historical cause is unproven:
the original abandonment case plus three image-attach cases passed 40 stress
iterations (160/160). Test builds now report only the failing stage and error
kind/OS code or HRESULT, not identity data. No retry or lock relaxation.

## Phase 8: configured loopback peers and Application scheduling

The configured renewal and Live join took 4.110 and 8.180 s respectively
before the change, versus 0.136 and 0.152 s with the original grouping.
Bind the resolver's first loopback for configured renewal, join, inbox and
sender fixtures that resolve the name again. Keep the actual DNS name, TLS,
scoped CA, deadlines and request counts. Prepared clients already know the
address. Keep the IPv4-only configured delivery probe for real fallback on
IPv6-first hosts (2.103 vs 2.191 s here).

Faster peers exposed an extra connection during last-Unit drain even under
the old groups. WM_QUIT can arrive after an authorization poll but before
destroyed windows are collected. Require a live host to dispatch a new unlink,
clear the busy state on direct join and refresh the journal after local flush.
Online and offline tests check no extra connection and renewed eligibility
when a hidden resident returns. A separate serial recovery case caught
`stage=replace hresult=0x80070005` in pairing setup. The denying party is
unknown. Publish a fresh protected, already-bound fixture once and reload it;
the registration and store tests still exercise first binding and replacement.
No production persistence changes or retries.

| Active serial cases | Before | After | Released work |
| --- | ---: | ---: | --- |
| `chrome` | 127 | 109 | 18 models, memory frames and hidden transactions |
| `authorization` | 107 | 97 | 10 private receiver fixture and persistence cases |
| `naming_import` | 68 | 11 | 57 private settings, save and hidden Art cases |
| `projection_sender` | 46 | 1 | 13 model/outbox cases and 32 hidden sender cases |

The 31 lightweight cases use the normal pool; 99 share the existing three
`private-auth` slots. Keep focus, shown windows, shortcuts, Live input and
package presentation serial. All 130 moves matched in default, ci and headless.
Application went from 790 to 660 serial, default/ci from 4,369 to 4,239.
CI inventory was unchanged (8,422 active, 357 ignored, no ignored moves).

| Same 345, default, six threads | Before | Fixes, old groups | Fixes, new groups |
| --- | ---: | ---: | ---: |
| Nextest execution | 130.138 s | 91.261 s | 52.406 s |
| Wall excluding build, admission and list | 131.148 s | 92.336 s | 53.672 s |

Matched binary IDs and exact names, one pass each, including 57 retained
serial controls. The last two measurements reused identical binaries (42.6%
less execution time from grouping alone). The retained serial controls took
52.342 s summed (48 Chrome, nine naming/import). The local four-thread `ci`
profile passed 498/498 in 135.898 s, including the 345, all 97 retained
receiver cases, identity, resolver, checkpoint and desktop controls.
This is a targeted comparison, not a workspace or release measurement.

## Phase 9: private chrome windows and serial fixture costs

The initial 351-case serial pass covered all 109 Chrome, 97 authorization,
78 Live and 67 remote Live cases. In three paired `visible_app` probes,
`sync_workspace_chrome` took 144–185 ms on the original desktop vs 33–40 ms
on a private desktop. Move 45 more owned-window tests to the existing joined
private desktop fixture. Keep real HWNDs, painting, capture, keyboard state and
Z-order assertions. Do not use a private desktop as proof of DXGI presentation.

| Active serial cases | Before | After | Released work in the existing three `private-auth` slots |
| --- | ---: | ---: | --- |
| `chrome` | 109 | 54 | Private desktop cases only; keep the foreground snapshot, cursor, timing and renderer matrices serial |
| `authorization` | 97 | 96 | Private software first frame; keep display recovery and visible receipt paths serial |
| `live` | 78 | 60 | Hidden synthetic frames for save, execution and links, plus three owned drain cases |
| `remote_live` | 67 | 58 | Seven hidden sources, descriptor limits and empty restore deadline; not viewer input, UIA or real Loom |

All three profiles changed only those 83 assignments. Application went from
660 to 577 serial, default/ci from 4,239 to 4,156. The full CI inventory still
has 8,422 active and 357 ignored cases, with no ignored assignment changes.

For serial collaboration content and stale-result matrices, poll the application
and pass the published wake instant to the sync scheduler. Keep the actual TLS
exchange, worker, wait handle and reap checks. First attach (12 fixtures) fell
from 10.370 to 1.282 s. Automatic cycles and the slow inbox still use real
time (slow inbox 4.073 vs 4.075 s). For chrome frame ownership, age only the
pending wheel timestamp; still dispatch the real timer. All 18 handoff cases
and the independent wall-clock wheel test remain. The 261 retained serial
controls in the timing batch fell from 196.997 to 145.359 s summed with
the old grouping.

| Same 344, default, six threads | Before | Fixtures, old groups | Fixtures, new groups |
| --- | ---: | ---: | ---: |
| Nextest execution | 230.414 s | 168.595 s | 148.701 s |
| Wall excluding build, admission and list | 231.515 s | 169.617 s | 149.695 s |

Each run passed the same exact binary IDs and test names once, using one
executable location and identical rebuilt binaries for the last two runs.
These are targeted local runs, not a full-suite estimate. Parallel case
durations overlap and can grow under contention; compare elapsed time.
In a separate Chrome-only comparison, the same 109/109 passed in 72.823 s
before and 46.762 s after (73.844 vs 47.715 s wall, excluding admission and list).
The local four-thread `ci` mix passed 159/159 in 53.744 s, including all
83 moves, schedule and timer controls, and the cleanup marker below.

Seven cases were verified separately, not disabled or reclassified. The
cleanup-marker guard twice failed the old no-extra-connection assertion:
an unrelated eligible unlink could start before the recovery check. Reject
configuration for that unlink, assert one attempt and a free slot, then
check the original denial, journal and socket invariants. The fixed case
also passed 10/10 stress iterations. Six JavaScript focus, hover and pointer
cases failed before and after (`SetForegroundWindow` returned false).
They still require the real interactive foreground; do not change the user's
foreground lock timeout or count these as passing.

### Viewer teardown and remaining application groups

The repeated 2.7–2.8 s Surface Viewer input cost was not a loopback connect
delay. In a timed menu-release run, input and peer completion took 685 ms;
shutdown ended at 2,743 ms with `Surface shutdown grace period expired`.
The synthetic mounting fixture acknowledged Active but had no lifecycle
endpoint to acknowledge Inactive. After the Viewer has released input and
been reaped, finish the synthetic mount using the same lifecycle handshake
as the independent-viewing cases. Keep the real TLS/WSS peer, HWNDs, frame,
editor, worker and shutdown checks. Cancel with an already revoked mount
must still report unresolved state, not receive a synthetic success.

Read back the real shutdown journal in the case's private pairing directory.
Previously, ignoring the shutdown error also hid exhausted append-only slots
in the default profile. Do not clear existing records, shorten the production
grace period or alter the 128-file quota.

History uses private storage and injected copy/drag operations. Pin arrangement
uses owned windows and fixture pixels. Chrome focus and capture use joined
private input desktops, never a switch of the interactive desktop. Keep the
three disclosure reentry cases on the original serial desktop: a parallel
trial failed `CloseDesktop` with `0x800700AA` after thread exit. Keep real
presentation receipts, renderer matrices, foreground and Viewer input serial.
Check hidden documents at projection save/reopen. Drive only the edit-rejection
and terminal-delivery case at published scheduler wakes; slow inbox, automatic
polling and backoff timing controls still run against real time.

The pin arrangement modal driver now gets the dialog HWND from its owner's
first `WM_ENTERIDLE` instead of polling thread windows before the dialog is
ready. Under load the worker used to panic before the dialog opened, leaving
it without a closer until Nextest killed the process at 90 s. Keep the worker
and real commands, verify visible dialog and disabled owner, request close
before asserting, join, then verify both layout scopes, DPI gap and undo.

The same 176 cases moved to the three-slot `private-auth` group in default,
ci and headless: authorization 61, chrome 39, history 38, pin_arrange 38.
Application serial membership fell from 577 to 401, default/ci from 4,156 to
3,980. Full CI inventory: 8,422 active, 357 ignored; no membership or ignored
assignment changes. No cases moved into unrestricted parallel execution.

| Same 246, default | Before | New fixtures, old groups | New fixtures, new groups |
| --- | ---: | ---: | ---: |
| Nextest execution | 134.961 s | 239.883 s | 130.023 s |
| Wall excluding admission, build and list | 136.068 s | 241.269 s | 131.851 s |
| Six serial Surface input cases, summed | 16.717 s | 11.983 s | 6.522 s |
| Unchanged 18-row renderer control | 8.545 s | 13.995 s | 25.073 s |

All three runs matched exact binary IDs and case names, once each. The last
two columns use the same rebuilt binary. These are observations under varying
machine load, **not** a controlled speedup estimate: the unchanged renderer
alone varied almost threefold. Heavy compilation and desktop contention also
produced timeouts and UI failures in earlier trials, including one Local Art
timeout with the original grouping. Do not relax deadlines or discard those
signals. The final local four-thread `ci` mix passed 264/264 in 135.857 s,
including the 246 and 18 shutdown, profile and recovery controls. This is not
a full-suite execution or physical cross-device evidence.

## Phase 11: renderer lifetime and Live waits

For a local test-only comparison, prepare both sets of binaries and metadata
before measuring. Use the same filter, profile, fresh disposable profile roots
and exact `(binary-id, test name)` inventory. Run sequentially outside build
admission; `$selection` below contains `--cargo-metadata`, `--binaries-metadata`,
`--config-file`, `--profile` and `-E` with their values for one side.

```powershell
python -B -I scripts/measure-native-iteration.py test --low-load -- cargo nextest run @selection --status-level pass --no-tests=fail
```

`--low-load` is opt-in for `test` and `reuse`, not a CI gate. Wait up to 15 min
for three consecutive one-second CPU samples at or below 35%, at least 6 GiB
available and no `rustc`, `lld-link`, `cl` or `link`. `admissionSeconds` is not
part of `wallSeconds`. During execution sample about once per second, subtracting
Job CPU (including exited children). Reject background average above 35%, peak
above 55%, detected compilers, insufficient available memory or missing counters.
Sampling cannot rule out short spikes or GPU contention. The meter never retries
or interrupts a test on load changes. Exit 125 indicates no usable measurement
on admission failure or a contaminated successful run; retain actual test failure
codes. Require complete metrics, `lowLoad: true` and exact pass membership on
both sides; do not compare against an older isolated best time.

Keep the 3 × 3 × 2 chrome handoff matrix serial on the interactive desktop.
A private desktop passed all HWND assertions but returned `DXGI_STATUS_OCCLUDED`
on all 12 D3D11 presents. Hold only the UI thread's existing device leases
between automatic rows: every row still creates and destroys its own application,
two documents, chrome, surfaces and gesture state. No production cache changes.
In diagnostic traces the six D3D11 surface starts originally took 2.57 s in
total. With retention the cold start took 464 ms and the next five 7–21 ms
each; 12/12 presents were confirmed. This isolates a repeated cost, not the
entire matrix time: window creation, DWM, input and teardown still vary.

The application error-exit probe spent about 2.03 s joining extension discovery
versus 5 ms draining Live. Use an owned TLS catalog subscription and join its
peer after the real `run` error. Wait for worker handles, actual queued messages,
TLS listener readiness and the attach request rather than fixed polling sleeps.
Keep observation stability intervals, revocation, cancellation and input checks.
The checkpoint pump uses the same published save/freeze reap deadlines as
the host: a worker can post its completion before its thread exits. The outer
test deadline is never a settlement event. Reset a Local Art host with held
input only after the viewer has applied both inputs, not just after the peer
recorded the requests before replying and client-side proof revalidation.

Move 36 hidden Live cases into the existing three-slot `private-auth` group.
Keep Alt-wheel opacity cases serial, including three previously parallel save
cases: hidden windows alone did not prevent a restoration opacity mismatch in
mixed execution. Keep capture gestures, crash children, real presentation and
Viewer input in `win32-serial`. Default/ci serial counts: 3,980 → 3,947
(Application 401 → 368); headless 3,930 → 3,897. CI inventory stays 8,422
active and 357 ignored.

Local diagnostic only (not a speedup claim): both default runs passed the same
150 exact tests, 111.628 s before and 110.193 s after. Estimated background CPU
was 93% / 94%, with minimum available memory 1.77 / 0.42 GiB. The matrix went
from 24.080 to 32.695 s under that pressure; the exit case went from 2.458 to
0.357 s. Three separate 15-minute admission windows expired before baseline
launch. The final local `ci` mix passed all 168 cases (same 150 plus catalog
and device controls) in 92.861 s.

### Low-load follow-up (Windows laptop, 2027-01-02)

Use one machine for both sides. Stage hash-checked prebuilt test binaries,
Nextest, the meter, manifests, metadata and each side's configuration on local
`C:`. Use a standard, interactive foreground session (not the SSH desktop),
fresh profile and temp directories per run, and no concurrent desktop tests.
`native/tests/support/temp_root.rs` also uses the **compile-time** repository
path. Verify its parent and provision the ordinary repository root on the test
machine before running; remapping Nextest metadata does not relocate `.tmp`.
Do not redirect it through a junction. The initial attempt without that root
failed 41/150 with OS error 3. Exclude it, not the affected tests.

On a Ryzen 7 4800H, 1920 × 1080 interactive desktop, compare A (original
binary and groups) with B (final binary and groups) in order AB, BA, BA, AB.
Verify exact names, ignored flags and group membership on the target. All eight
`default` runs passed the same 150 cases once each (14 Chrome, 97 Live, 39
remote Live). Serial / private-auth / unrestricted counts changed from
98 / 33 / 19 to 65 / 66 / 19. No change to the three-slot limit.

| Median of four runs per side | A | B |
| --- | ---: | ---: |
| Wall, excluding build, transfer and admission | 41.451 s | 35.435 s |
| Nextest execution | 41.247 s | 35.236 s |
| Process-tree CPU | 39.398 s | 40.164 s |
| Chrome 18-row matrix in the mix | 5.403 s | 5.800 s |
| Live error exit in the mix | 2.127 s | 2.139 s |

Wall time fell 14.5% (5.63–6.27 s saved in each pair), not a reduction in
total CPU work. The final `ci` selection passed 168/168 in 36.882 s Nextest,
37.091 s wall, including 13 catalog and five device controls. All nine runs
had complete low-load receipts: 14.17–17.34% average background CPU, peak
45.02%, at least 7.34 GiB available and no compiler detected. These are
focused test runs, not a full suite, build benchmark or cross-device test.

Two additional low-load runs of the final binary with the **original** groups
passed 150/150 in 42.095 and 42.355 s wall. The batch gain depends on the
new scheduling, not just the fixture edits. To check the matrix slowdown,
run only the matrix and error exit with `--test-threads 1` (AB, BA). The
matrix took 4.190 / 4.269 s before and 3.808 / 3.616 s after. Separate
diagnostic traces confirmed 12/12 D3D11 presents on both sides; six surface
starts totaled 435 → 128 ms. The isolated gain did not survive the higher
concurrency of the mix. Error exit still took 2.126–2.144 s in isolation;
the earlier fast exit on the development machine did not reproduce here.

## Phase 12: isolate error exit and schedule the render matrix

The catalog subscription and local Loom auto-connect are independent. On the
same laptop, a diagnostic run attributed 1.999 s of a 2.137 s error exit to
`local_loom.shutdown()` joining the connection task; Live drain took 2.8 ms.
The ordinary message pump can start discovery before consuming `WM_QUIT`.
The identity HTTP request has a two-second timeout and checks cancellation
after the request. With the unchanged binary, pausing auto-connect **only in
the disposable profile** took 0.123–0.135 s versus 2.129–2.147 s enabled.
A private loopback manifest recorded `GET /v1/otter/identity` and answered
immediately (0.153 s). Neither diagnostic override is needed in the final run.

Give the test its own pending local connection via `test-support`. Use the
real task, wake, cancellation and join path without contacting a user's Loom.
Require cancellation by the time `run` returns, in addition to the existing
catalog handshake/disconnect, error, UI pump and worker-count assertions.
This does not shorten production HTTP timeouts or measure real network exit.

The instrumented matrix took 3.790 s alone versus 5.894 s in the mix. Across
18 rows `visible_app` grew from 1.726 to 2.948 s, including 0.933 → 1.624 s
in initial menu/chrome sync. On the same uninstrumented binary, changing only
matrix priority moved its completion from 78th to 150th and cut it from
5.796 to 3.534 s. Give just this case priority `-1` so short parallel jobs can
drain first. Priority is not an exclusivity guarantee: keep `win32-serial`,
the interactive desktop, all renderer/mode/gesture rows and fresh windows.

Repeat Phase 11's laptop protocol (2027-01-02, AB, BA, BA, AB) with the
Phase 11 final build as A. All eight runs passed the identical 150 cases
(65 serial, 66 private-auth, 19 unrestricted). Both separate graphics traces
confirmed 12/12 D3D11 presents with `S_OK`.

| Median of four runs per side | A (.35) | B (.36) |
| --- | ---: | ---: |
| Wall, excluding build, transfer and admission | 35.312 s | 32.836 s |
| Nextest execution | 35.119 s | 32.651 s |
| Process-tree CPU | 40.219 s | 39.703 s |
| Live error exit in the mix | 2.144 s | 0.129 s |
| Chrome matrix in the mix | 5.938 s | 3.6495 s |
| Sum of 14 Chrome durations per run | 15.0195 s | 13.7445 s |

Wall fell 7.0% (2.44–3.16 s saved per pair). The matrix finished 76th–78th
before and last after. Some contention shifted: the other 13 Chrome durations
summed to 9.082 → 10.071 s at median, so do not add individual savings.
The final `ci` selection passed 168/168 in 34.243 s Nextest, 34.439 s wall.
All nine low-load receipts had 15.16–17.96% average background CPU, at least
7.28 GiB available and no compiler. Workspace inventory (8,422 active, 357
ignored) and group assignments were unchanged; this was not a full-suite run.

## Phase 13: overlap observation waits with parallel rendering

On the same laptop, moving all seven serial Chrome tests behind the initial
parallel work reduced their summed duration by 1.72 s, but the other serial
Live cases outside remote Live grew by 1.34 s. Wall only moved from 32.550
to 32.406 s (same .36 binary, BAAB). Instead give just the three Source
observation tests priority `1`. Their sampling waits overlap the first burst
of parallel work. Keep the foreground probes first, the matrix at `-1` and
all real-window isolation rules. Do not front-load Source input as well:
those eight tests grew from 1.72 to 2.27 s in a scheduling-only trial.

The 2.394 s stable/change/stop trace contained four real UIA scans (234,
125, 125, 127 ms) and three inter-scan waits (510, 508, 501 ms). Stop to
reap took 32 ms, capture shutdown 3 ms. Keep the production 500 ms cadence,
two-sample stability, restricted child and TLS acknowledgements. Wake the
Source fixture for synchronous UIA messages instead of sleeping after each
drain; retain the 1 ms fallback for peer atomics and the absolute deadline.
Check password masking and no late publication through peer join. A broader
message/socket change slowed the six Viewer input cases in isolation (3.129
to 3.446 s summed); discard it and leave the input fixtures unchanged.

With the **same .36 schedule** and `--test-threads 1`, run Source observation
and interaction plus Viewer interaction (17 exact tests, ABBA). All passed
in the same order. Median wall was 9.803 → 8.914 s; the stable/change/stop
case took 2.384 → 2.024 s. Repeating Phase 11's mixed protocol on 2027-01-02
with the final schedule gave smaller per-observation gains under contention:

| Median of four runs per side | A (.36) | B (.37) |
| --- | ---: | ---: |
| Wall, excluding build, transfer and admission | 32.892 s | 30.9125 s |
| Nextest execution | 32.7125 s | 30.726 s |
| Process-tree CPU | 39.586 s | 38.508 s |
| Sum of six serial Chrome cases outside the matrix | 6.094 s | 4.4665 s |
| Sum of all 13 Chrome cases outside the matrix | 10.1295 s | 7.994 s |
| Chrome matrix | 3.622 s | 3.6315 s |
| Source stable/change/stop | 2.3875 s | 2.3285 s |
| Sum of all Source cases | 7.918 s | 7.9375 s |

All eight 150-case runs passed (65 serial, 66 private-auth, 19 unrestricted).
Wall fell 6.02%, saving 1.798–2.061 s per pair. Source overall was flat;
do not add overlapping test durations or infer a suite-wide gain. Separate
traces confirmed 12/12 D3D11 presents on each side. Final `ci` selection:
168/168 in 32.191 s Nextest, 32.399 s wall. All nine low-load runs had
14.76–17.09% average background CPU, at least 7.32 GiB free and no compiler.
The workspace inventory and all group assignments were unchanged.

## Phase 14: measure real window setup and Live startup

On the same Windows laptop (2027-01-02), use separate, untimed-for-comparison
diagnostic builds. With one test thread, the 18 Chrome handoffs spent 1.660 s
in two-document setup, including 0.898 s in the first Chrome sync. The first
automatic D3D11 device took only 58 ms in a second trace. Start each row in
its requested mode rather than showing and painting All first. Still create
four endpoint HWNDs and verify visibility; keep real paint, both documents,
all 18 gestures and the interactive serial group. Check already-painted strip
and border mode changes separately with the existing mode-cycle cases.

For Viewer, showing the window and obtaining the first frame took 3.229 s
summed; peer join and application shutdown together took only 0.165 s. In
two cold probes D3D11 creation took 42 and 114 ms. Only input/observation
fixtures overlap a fresh free-threaded device start with TLS and host setup.
Join even on unwind, publish on the UI thread through the existing warmup
path, and release the extra reference after the pixel check. Keep cold join,
cancel, close-before-Ready, hardware validation, fallback and actual window
resources intact. Only empty event batches need the fixture's poll delay.

Four Checkpoint loads spent 142–208 ms each awaiting prepared sessions,
versus 13–17 ms for state, hidden windows and publication. The 32×32 companion
PNG was restored at 1000×720. Size only its seed window to 160×120, retaining
both real 64×64 Live windows, WARP frames, disk and OS lease recovery, abrupt
child exits 83/84 and all prior assertions. Also verify the restored document
count (two staged, three committed).

Compare uninstrumented .37 (A) and .38 (B) with identical Nextest config.
Select all 21 Viewer tests, the matrix and the abrupt exit case from Phase
11's filter with `--test-threads 1` (BA, AB). All four runs passed in the
same order. Median wall fell 15.848 → 13.197 s (16.73%); matrix 3.623 →
3.231 s, summed Viewer 10.635 → 9.003 s, crash 1.297 → 0.688 s.

Repeat the Phase 11 mixed protocol (AB, BA, BA, AB), not a comparison with
the previous day's best. All eight runs passed exactly 150 cases each.

| Median of four runs per side | A (.37) | B (.38) |
| --- | ---: | ---: |
| Wall, excluding load admission | 31.207 s | 28.567 s |
| Nextest execution | 31.015 s | 28.3765 s |
| Process-tree CPU | 38.6875 s | 38.0938 s |
| Chrome matrix | 3.7355 s | 3.250 s |
| Sum of 21 Viewer cases | 10.5745 s | 9.092 s |
| Checkpoint abrupt exit | 1.2825 s | 0.665 s |
| Sum of 13 other Chrome cases | 7.978 s | 8.0855 s |

Wall fell 8.46% (2.364–2.716 s per pair); other Chrome cases were slightly
slower in aggregate. Do not sum overlapping durations. Both separate traces
confirmed 12/12 D3D11 presents with `S_OK`. Final `ci`: 168/168 in 29.944 s
Nextest, 30.142 s wall. Across those nine low-load runs, average background
CPU was 16.13–19.46%, with at least 7.29 GiB free and no compiler. The four
additional mode-cycle tests passed with the same build and a host-only binary
filter (the first unscoped listing required unstaged crate directories).
Workspace inventory and group assignments were unchanged; not a full run.

## Phase 15: Source first frames and Chrome zoom ownership

On the same Windows laptop (2027-01-02), instrument eight cases separately
from the comparisons. In the stable/change/stop case, the four real UIA
scans took 124, 29, 30 and 30 ms with one test thread. Three inter-scan
waits took 504, 514 and 515 ms; stopping and reaping took 40 ms and capture
shutdown 4 ms. The long pole is the two samples per value, not a shutdown
timeout. Keep the real 500 ms cadence, restricted child, TLS acknowledgements,
password exclusion, lease cancellation and no-late-publication checks.

The 2×2 WARP input took 30–33 ms to produce. Start each constant texture
independently during TLS and window setup, joining the scoped worker even
on unwind. The original LiveJob still publishes and retires it. Joint and
streaming cases still create their own textures on the capture worker.

Across the two six-step zoom tests and three four-step translucent rows,
waiting for the idle timer alone cost 1.043 s (median 41 ms per wheel).
In the ownership-only fixture, require the original timer registration and
rearm it for the earliest OS tick after aging the motion. Still dispatch
real WM_TIMER messages, paint the host, flush DWM and verify the same border
and frame ownership. Leave production timing and the dedicated timer tests
unchanged. Overlap fresh hardware startup only for the automatic zoom rows.
Separate traces showed D3D11 surface setup of 73 → 16 ms for default zoom
and 103 → 26 ms for translucent idle; both builds confirmed 1 and 2 S_OK
presents respectively, and neither used D3D11 for the software resize case.

Compare uninstrumented .38 (A) and .39 (B) with identical Nextest settings.
From Phase 11's filter select `::live_source::`, `::refresh_tests::` and
`::stationary_tests::` with `--test-threads 1` (BA, AB). All four runs
passed the same 31 cases in identical order. Median wall fell 13.904 →
12.453 s (10.43%). Stable/change/stop took 2.020 → 1.977 s, the three
observation cases summed to 3.8625 → 3.753 s and the other 15 Source cases
to 3.264 → 2.7985 s. Do not compare these isolated times to mixed timings.

Repeat the Phase 11 mixed protocol (AB, BA, BA, AB). Each of eight runs
passed exactly the same 150 cases: 65 serial, 66 private-auth and 19 global.

| Median of four runs per side | A (.38) | B (.39) |
| --- | ---: | ---: |
| Wall, excluding load admission | 28.5095 s | 27.2204 s |
| Nextest execution | 28.325 s | 27.0375 s |
| Process-tree CPU | 37.9453 s | 37.8359 s |
| Source stable/change/stop | 2.4085 s | 2.372 s |
| Sum of 18 Source cases | 7.8565 s | 7.3765 s |
| Default zoom | 0.8685 s | 0.6735 s |
| Software resize | 0.8725 s | 0.741 s |
| Translucent idle | 1.626 s | 1.223 s |
| Chrome handoff matrix | 3.3005 s | 3.046 s |

Wall fell 4.52% (1.234–1.303 s per pair); process CPU was nearly flat.
Do not add overlapping durations. The separate matrix traces confirmed
12/12 D3D11 presents with S_OK on each side. Final `ci`: 168/168 in
28.703 s Nextest, 28.907 s wall. All nine runs met low-load admission,
with 16.85–19.93% average background CPU, at least 7.29 GiB free and no
compiler. All six separate wheel animation cases passed on the laptop.
Workspace inventory and group assignments were unchanged; not a full run.

## Extraction decisions

Keep the updater separate from host tests, including its embedded scripts and
publisher checks. Long-capture timing and frame selection reuse core; frozen
input lives in media and HWND lifetime stays on the desktop. Preferences and updater share validated
proxy values, not a profile manager. Core owns preferences menu selection,
scroll policy, placement math and OCR-to-mask geometry. Media owns saved
template validation and WIC composition under the shared pixel budget. It also
owns DirectWrite, text frame construction, viewport math and intrinsic layout;
tests depending on presentation or painted pixels stay with their host. The
host still owns settings persistence, export controls, timers, HWNDs, barcode
decoding orchestration and cancellable WinRT work. Keep these adapters thin;
do not introduce library-to-host back-edges or duplicate fixtures.
