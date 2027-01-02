# Building Otter for development

For Windows x64, use Rust MSVC, Visual Studio C++ Build Tools and the Windows SDK
(`llvm-rc.exe` can also compile Windows resources). Node.js 22 runs version and packaging
helper scripts; no npm dependencies need to be installed. Python 3.11+ runs archive startup
probes and joint tests. The first fetch downloads locked crates and the pinned NeuroDesign
Git commit; no adjacent NeuroDesign checkout is required. Set `OTTER_NATIVE_RC` only when
the resource compiler cannot be found on PATH.

```powershell
cargo fetch --locked --manifest-path native/Cargo.toml
npm run dev
npm run verify:local
```

### Graphite native controls

Debug and Release use the same Graphite controls from the locked NeuroDesign commit. No preview
flag, adjacent checkout or Cargo path override is needed. From the Otter root, after fetching the
locked dependencies, run these focused regressions:

```powershell
cargo nextest run --locked --offline --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml -p otter-native --lib --no-tests=fail -E 'test(expanded_port_hit_region_and_link_endpoint) | test(scheme_b_distinguishes) | test(edit_strip_icons_paint_distinct) | test(dropdown_modal_refresh) | test(overlay_strip_tracks_live_band) | test(pin_settings_tabs_commit) | test(total_tab_attaches_candidate) | test(shown_panel_dispatches) | test(::application::chrome::) | test(::compare::spatial_tests::) | test(desktop::modal_message::tests::) | test(desktop::edit_properties::color_picker::) | test(desktop::color_dialog::) | test(desktop::extension_notices::tests::) | test(native_menu::) | test(focused_deletable_card) | test(final_pin_tree)'
```

Optionally point `OTTER_TEST_STRIP_ICON_DIR` at a fresh empty directory for the private-desktop PNGs.
For the pin viewport, parameter window and auxiliary candidate grid, set `OTTER_TEST_PANEL_DIR` to a fresh empty directory. These are client renders of test HWNDs, not screenshots of live documents. Existing files are never overwritten.
For the two ports set `OTTER_TEST_PORT_DIR` to another fresh empty directory before running `expanded_port_hit_region_and_link_endpoint_follow_the_outer_anchor_without_new_windows`. The six PNGs combine the production port and border painters with a solid test pin; the test separately checks untouched image pixels and the absence of transparent seams. They are not desktop captures.
Keep local Cargo path overrides out of candidates. Update the Git revision and lockfile together;
the candidate verifier checks the exact checkout and the inventory of shared control sources.

`npm run dev` builds both the main program and its companion Live DLL. `check:fast` requires
an installed nightly toolchain; `test:nextest`, `test:full` and `verify:local` require `cargo-nextest`.
Ordinary builds require neither. Select focused regressions by their actual owning crate
to avoid zero matches after tests move:

### Fast local hand-test build (not release evidence)

For everyday functional hand-testing run `npm run dev:instant`. This is the
`-Profile dev-instant` variant of `scripts/build-native-local-fast.ps1`: an
unoptimized, incremental host without LTO and with the optimized codec, VM and
runtime overrides. Running the script directly still defaults to `local-fast`.
See [native iteration](NATIVE_ITERATION.md) for the domain map, queue and benchmark.
Pass `-Timings` when recording Cargo HTML timings.
Use `-PlanOnly` to inspect the explicit Cargo command and output locations first.
Only the Windows local application data folder's `Otter\DevBuildCache` subtree
on C: is accepted for `-TargetDirectory`. Repository paths must be absolute on C:.
Keep it private to this user. Reparse points on the checked paths are rejected;
the checks do not protect against concurrent replacement by an untrusted writer.
Automatic jobs fall from six to three with competing compilers, less than 6 GiB
available memory or an unavailable memory reading. Explicit `-Jobs 1..6` can only lower this limit.
The local-fast profile uses a separate reusable cache under LOCALAPPDATA, incremental
compilation, optimized build scripts/proc-macros, `line-tables-only` host panic locations,
and 16 code generation units, without cross-crate full LTO or symbol stripping. The initial
cold build can still be expensive; subsequent edits benefit from the warm cache.
The EXE and companion Live DLL remain together. Exit any previous instance of the selected profile
before rebuilding. Never run concurrent Cargo builds on the same target cache. This path does not package,
certify performance or change the existing release and CI quality gates; continue to
use the documented release candidate path for formal package and runtime verification.

The product CI uses a pinned Nextest runner (`profile = ci`) with process isolation: pure library,
layout, codec and protocol cases run concurrently across runner cores. Tests sharing the actual
desktop, clipboard, UIA focus, Z-order or WARP capacity serialize in `win32-serial`. Reviewed hidden
authorization fixtures use a separate three-slot group; see the [resource boundaries and timing probe](NATIVE_ITERATION.md#phase-5-nextest-resource-groups).
Daily pushes, pull requests and ordinary releases run the `slim`
test tier (all foundational workspace crates, `integration` startup contracts and diff-impacted host
domains). Missing diffs, unknown paths, shared crates, build and CI inputs use `full`; desktop files
select the desktop namespace rather than guessing Rust module names from filenames.
Local `npm run verify:local`, manual **Build Otter EXE** dispatches with
`full_tests=true`, and every 5th public `vx.y.z` milestone release run all
non-ignored tests in the `full` workspace inventory plus Cargo doctests.
Real-foreground smoke cases have scheduling priority. The normal tier collects all
Nextest failures in its selected inventory across both accounts; the full tier also
runs doctests. Any failure still blocks packaging. On an official `main` repair push,
the interactive job first retests identifiable failed Nextest cases from the preceding
commit's failed product run in both original accounts. It reuses that compilation for its
normal tier. A failed preflight blocks the stable product check, even if the concurrently
scheduled standard shards pass; a passing or empty preflight cannot replace the normal tier.
Missing logs, non-test failures, PRs and
manual dispatches use the normal gates directly. No history token is passed to tests.
On disposable GitHub-hosted Windows runners only, the Nextest step temporarily
sets the **in-memory** foreground lock timeout to zero and restores the previous
value before packaging. This allows isolated test processes to request focus
without a human clicking through Windows Terminal. Tests must still obtain and
verify the actual foreground HWND; no assertion, test or product policy is replaced.
After change classification, two standard-account test VMs, one interactive test VM
and the separate Release startup VM are eligible together. Each test VM verifies
locked third-party sources and builds the exact checkout; executable test artifacts
are not exchanged. The standard jobs run disjoint shards as temporary non-administrator
`OtterTestUser` accounts. The other job runs the account complement on its original desktop.
Sharding keeps measured slow cases together where selected, otherwise uses a hash split.
Both tiers use the same test profile and selection rules. Only the `slim` Nextest build
uses `line-tables-only` for `otter-native` so host panics retain source locations;
`full`, standalone preflight, doctests and Release keep their default build settings.
`win32-serial` still permits one case at a time per VM.
The stable `build-windows-exe` check requires successful contracts, every selected
test identity passed once in the expected account, and the independent Release startup.
If a repair requires another attempt, rerun **all jobs**; evidence from different attempts
does not satisfy the product gate.

To run the worker's three-mode end-to-end check locally:

```powershell
cargo nextest run --locked --offline --manifest-path native/Cargo.toml -p otter-media --lib -E 'test(=bounded_worker_process::session::tests::terminal_boundary_requires_successful_exit_and_no_extra_output)'
```
This local result does not claim GitHub-hosted worker execution.

The pixel-budget stress cases remain ignored by default: they reserve nearly
all of a process-global budget and cannot share a `cargo test` process. To run
them without enabling unrelated hardware probes or private child entries, use
Nextest's per-test process isolation and this exact filter:

```powershell
$budget = @(
    'test(=erase::tests::broad_erase_with_partial_edge_tiles_still_fits_the_dense_budget)'
    'test(=erase::tests::narrow_erase_does_not_pay_for_empty_tile_columns)'
    'test(=erase::tests::thin_diagonal_erase_still_fits_when_a_dense_mask_cannot)'
    'test(=erase::tests::tiny_erase_preserves_small_remaining_budget)'
    'test(=editor::raster::tests::multiple_raster_undo_redo_never_needs_another_frame)'
    'test(=erase_job::tests::two_layer_budget_failure_keeps_document_and_redo_then_releases_all_leases)'
) -join ' | '
cargo nextest run --locked --offline --workspace --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml --profile default --run-ignored only --no-tests=fail -E "$budget"
```

Native hit/focus fixtures use a private desktop without switching the user's input
desktop. They retain real HWND, focus, message and cleanup assertions, but do not
replace foreground-behavior acceptance on a shared interactive desktop. The edit-strip
toggle fixture verifies `WM_COMMAND/BN_CLICKED` delivery, not physical button input.
On systems where WIC reports an unavailable component, admitted static WebP stickers
may use the existing bounded Surface child; larger or animated WebP still depends on
WIC and does not receive enlarged worker limits.

```powershell
npm run check:fast
npm run test:changed -- -PlanOnly
npm run test:batch -- -Flow pin -LibrariesOnly
npm run test:batch -- -Flow annotation
npm run test:focused -- -Domain interaction
npm run test:focused -- -Domain ocr-formula
npm run test:focused -- -Domain updater
npm run test:focused -- -Domain core -Filter 'test(/long_capture::recording_schedule::/)'
npm run test:focused -- -Domain live -Filter 'test(/live_hover/)'
npm run test:focused -- -Domain runtime -Filter 'test(/loom_handshake/)'
npm run test:effective-lines
python -m unittest discover -s scripts/tests -p 'test_ci_*.py'
```

These are alternatives, not a checklist. For added or relocated host tests,
use the [single inventory and execution pass](NATIVE_ITERATION.md#one-host-build-for-ci-inventory-and-execution)
instead of first compiling a scoped host with different features.

## Compilation-only CI

`Compile Windows (no package)` (`.github/workflows/compile-windows.yml`) runs by manual dispatch (`workflow_dispatch`) so pushes to `main` do not duplicate `Build Otter EXE` compilations. It executes `npm run build`'s locked Release workspace
command with Rust 1.95.0, compiling both `otter.exe` and `otter_live_hover_hook.dll`.
Only a JSON receipt is uploaded: the exact GitHub/checkout commit, lockfile digest and
the nonempty EXE/DLL sizes and SHA-256 digests. No executable, ZIP or Release is uploaded.
This lane does not run or approve product tests, packaging or runtime acceptance.
The independent `Build Otter EXE` workflow and stable `build-windows-exe` gate still
require the selected tests, a Release build, and the runtime startup checks.
They retain the Release provenance and startup receipt, not an EXE or ZIP.

## Internal ZIP and runtime startup

To request a fresh GitHub candidate explicitly, use **Package Otter Windows candidate**
on `main` after **Build Otter EXE** passes for that commit. Pass `expected_sha` to
reject a dispatch that lands on a newer `main`. Download `otter-portable-windows-x64`
from the candidate run; the workflow verifies the ZIP independently and compares
startup coverage on the same EXE/DLL before and after archive extraction. Its
receipts are separate from the product tests. See [release provenance](../release/release-provenance.md) for
the separate release validation and official tag paths.

The candidate dispatch's `scoped_defender` option is **off by default**. When
explicitly enabled, `expected_sha` is required. Only the exact clean source on
the official `main` workflow's GitHub-hosted Windows runner is eligible. If
Defender contextual exclusions are supported and on-access scanning is active,
the option scopes only `.rlib` and `.rmeta` files in a new private Cargo
intermediate directory to the compile step. Source, caches, EXE, DLL and ZIP
are outside the scope; this run restores but does not publish a cache entry.
Check the `Otter candidate Defender` log for the actual mode. `scoped-configured`
must be followed by `restoration=verified` before the package can proceed;
`inactive-not-applied`, `unsupported-not-applied` and `unavailable` do not mean
an exclusion took effect. PRs, public release and its no-write rehearsal,
self-hosted runners and local builds do not use this option.

Run from the Otter root. Use new paths for candidate, package and runtime-evidence directories.
`-TargetDirectory` is a fixed, reusable candidate build cache: do not write to it concurrently
or recreate it for each run. This packaging script requires output and cache directories to be
outside the repository and not contain one another. Normal iteration still reuses `native/target`.
Keep all active resources on local `C:`, not network drives or redirected user folders.

```powershell
.\scripts\build-native-candidate.ps1 -OutputDirectory ../Release/Otter/candidate -TargetDirectory ../Release/Otter/target
.\scripts\package-native-candidate.ps1 -CandidateDirectory ../Release/Otter/candidate -OutputDirectory ../Release/Otter/package
$zip = Get-ChildItem ../Release/Otter/package -Filter '*-internal.zip' -File
.\scripts\verify-native-package.ps1 -ZipPath $zip.FullName
python scripts/tests/native-package-runtime.py --package-dir ../Release/Otter/package --evidence-dir ../Release/Otter/runtime
```

Cross-check the original package, provenance digests and evidence. Release builds exclude the
development `--smoke-test` modules by default. Debug integration tests cover the full smoke suite;
Release integration smoke tests require `--features smoke-test` in the Cargo command. Unit-test
helpers remain under `cfg(test)`, and default Release integration tests separately verify smoke rejection.
Launch the executable extracted from the ZIP with an isolated profile: execute `--workspace-check` and `--session-check`
with an external PNG asset, including hidden window creation, Direct2D drawing, device recreation
and verification that the input PNG is unchanged. Check that an empty profile creates no workspace
file and that `--smoke-test` and invalid arguments are rejected as expected. A separate no-argument
launch verifies a stable resident workspace without a blocking modal on a private non-interactive
desktop, then stops the owned process tree. This does not test the visible Explorer tray.
Release retains default
unwinding so worker panic reporting and destructor-based file-replacement recovery are not bypassed;
size optimizations must preserve these recovery contracts.
The two hidden startup checks have 60-second hang limits; the three argument-rejection checks have
15-second limits. Resident startup has a 30-second limit. No session-fixture directories remain
after the probe completes.
Receipts record actual duration, limits, exit codes and success markers; these limits are not
cold-start performance metrics.
Do not replace a running Otter instance. Follow [Live joint testing](../features/LIVE_JOINT_TESTING.md)
and [projection joint testing](JOINT_TESTING.md) for real desktop integration checks.
Keep the EXE and adjacent DLL together when trying the complete package. Internal packages are unsigned
and are not public releases.

## Measuring Release footprint

Compare **bare x64 Release EXEs**, not an installer or ZIP. Keep each EXE with
its matching DLL and record SHA-256, source revision/tree, compiler and profile.
On Windows, run from the repository root with trusted binaries on the local `C:` drive:

```powershell
python -I -B scripts/tests/measure-native-runtime.py --baseline $oldExe --baseline-sha256 $oldSha --candidate $newExe --candidate-sha256 $newSha --rounds 5 --idle-seconds 5
```

The meter verifies both digests. It alternates both builds, discards the warm-up
and writes the observations and paired deltas to a new `.tmp/runtime-meter-*/measurement.json`.
Hidden workspace and synthetic 1080p session checks paint twice and recreate the
device. Their wall time covers startup **through exit**; peak commit and CPU
include the watchdog. A separate idle scenario measures a resident workspace on
a non-interactive window station with a fresh profile and no Loom discovery.
This does not measure Explorer tray integration, an interactive screen capture,
real recording throughput or GPU memory. Summed working sets can count shared
pages twice. Check ranges and host load before attributing timing differences.

## Investigating unexpected exits

Preserve the affected package, workspace and original diagnostics. Record EXE/DLL digests,
startup arguments, PID and exit code; distinguish normal exit, external termination and program errors.
First verify actual ZIP startup as described above, then reproduce with a separate profile and
a source window you own, without closing user instances or sending global input. For Live failures,
inspect the source window and recovery journal: process exit alone does not prove that input,
hover windows or source permissions have been released.
