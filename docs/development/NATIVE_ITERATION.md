# Native development loop (Windows)

Use the smallest command that exercises the changed behavior. The package,
features and Cargo profile select what to **compile**. A Nextest filter selects
what to **run**. A green filtered run alone does not prove every intended case
was present. Run from the checkout root:

```powershell
npm run test:focused -- -Domain core -Filter 'test(/long_capture::(automatic|stable|recording_schedule)::/)'
npm run test:focused -- -Domain updater
npm run test:focused -- -Domain prefs-model
npm run test:focused -- -Domain ocr-scan
npm run test:focused -- -Domain beautify
npm run test:focused -- -Domain surface-layout
npm run test:focused -- -Domain export -Filter 'test(projection_beautify_wraps)'
npm run dev:instant
```

| Owner | `-Domain` | Compilation boundary |
| --- | --- | --- |
| Library | `core`, `media`, `runtime`, `updater` | Only that library's test target and its dependencies; no host link |
| Preferences policy / OCR masking geometry | `prefs-model`, `ocr-scan` | `otter-core` library, narrowed to the owning module |
| Template rendering | `beautify` | `otter-media` library, narrowed to `export_beautify` |
| DirectWrite, text selection, style inheritance, image/grid measurement and reflow | `surface-layout` | `otter-media` library; use host `surface` for presentation, pixel output and window integration |
| Single host area | `live`, `surface`, `save`, `capture`, `loom`, `canvas` | One corresponding `test-*` feature |
| Host export panel / settings | `export` | `test-capture,test-save` |
| Host OCR / silent capture | `ocr` | `test-capture,test-loom`; pure text/code algorithms belong to `core` |
| Unbounded host impact | `host` | Explicit unscoped host library, not integration tests |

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

### One host build when a full CI inventory is already required

For a host test move, do not build a second scoped test binary **just** to
run the affected cases. With the `full` tier, give `test:inventory` the exact
rows (binary ID, one space, module-qualified case name) separated by commas:

```powershell
$cases = @(
    'otter-core preferences_model::tests::preferences_cache_megabytes_round_trip_every_byte_without_rounding'
    'otter-native desktop::composition::relay::sessions::tests::terminal_classification_keeps_revocation_and_window_failures_visible'
) -join ','
npm run test:inventory -- -Cases $cases
```

Local `test:inventory` and `test:full` first run `cargo test --workspace --lib
--no-run` with the same lock, target and offline policy as the next step. This
prepares the library test executables without running them, so Cargo does not
compile the large host test harness alongside the regular library needed by
the EXE and integration tests. A failed preparation stops the command. This
is not `cargo check --tests`, a second feature set, or a replacement for any
Nextest, doctest or CI gate. Focused runs and nightly checks skip this stage.

With `-Cases` the command streams an **unfiltered** workspace list with the CI profile, checks every
row case-sensitively and runs only those pairs with the default profile in one
lease. Both steps use the same Cargo inputs, without scoped features. Cargo
still checks freshness. Missing rows or a failed list stop execution; check
the Nextest summary for the actual result. Supply up to 64 distinct rows and
6,000 characters. Omit `-Cases` for the original list-only command. Pass
`-PlanOnly` to preview either plan without joining the lane.

This does not validate a changed scoped gate, a `slim` selector, a restricted
worker, or a real desktop. Keep those checks separate. Ordinary library edits
do **not** need this expensive workspace command.

For changes to these local tools, run `npm run test:dev-tools -- -FixtureRoot <directory>`
with an existing disposable C: directory outside the checkout. The suite uses
an isolated junction, a private mutex and short child processes, not Cargo.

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
   a `rustc` or `lld-link` already commits at least 4 GiB, admission waits for
   available RAM or for the competing compiler to drain, within the same
   30-minute deadline. The threshold is 18 GiB for host tests, inventory and
   full tests (based on the first 16.86 GiB run), 6 GiB otherwise. Without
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

## Extraction decisions

Keep the updater separate from host tests, including its embedded scripts and
publisher checks. Long-capture timing and frame selection reuse core; input and
HWND lifetime stay on the desktop. Preferences and updater share validated
proxy values, not a profile manager. Core owns preferences menu selection,
scroll policy, placement math and OCR-to-mask geometry. Media owns saved
template validation and WIC composition under the shared pixel budget. It also
owns DirectWrite, text frame construction, viewport math and intrinsic layout;
tests depending on presentation or painted pixels stay with their host. The
host still owns settings persistence, export controls, timers, HWNDs, barcode
decoding orchestration and cancellable WinRT work. Keep these adapters thin;
do not introduce library-to-host back-edges or duplicate fixtures.
