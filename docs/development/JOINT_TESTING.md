# Otter and Loom joint verification

| Path to verify | Procedure |
| --- | --- |
| Signed first recognition, mixed Live DLLs, paint measurements and second Windows host | [Isolated native gates](#isolated-native-gates) · [0.3.6 results / 中文](OTTER_LOOM_036_ACCEPTANCE.md) |
| Redacted PNG → local and paired Loom → authorized MCP read | [Visual context joint testing](#visual-context-joint-testing) |
| Offline layers, image model inventory and one-shot synthetic tests | [Layered pin joint testing](#layered-pin-joint-testing) |
| Single Loom, device/group catalog visibility, and actual presentation after automatic acceptance | [Two-machine acceptance](#two-machine-acceptance) |
| Loom-managed pin double-click policy: authenticated HTTPS, publication, receipt, and restart | [Pin interaction joint testing](#pin-interaction-joint-testing) |
| QR/link v2: account invitations, PNG sync between two Loom instances on one machine, reopening and unlinking | [Account PNG joint testing](#account-png-joint-testing) |
| Single-Loom LAN Live: WGC, H.264, reconnection, revocation and input release | [Live joint testing](../features/LIVE_JOINT_TESTING.md) |
| Signed color-transfer Art: Loom Bridge to native D3D11 PNG output | [Color-transfer Art joint testing](#color-transfer-art-joint-testing) |
| Signed A/B compare Art: one formal output and a native wipe of the two inputs | [A/B compare Art joint testing](#ab-compare-art-joint-testing) |
| Signed Image Compress Art: exact PNG and JPEG files from native formal output | [Image compression Art joint testing](#image-compression-art-joint-testing) |
| Image Search: reordered and missing candidates against a loopback provider | [Image Search Art joint testing](#image-search-art-joint-testing) |
| Background removal: transparent PNG on the formal output port, retained after rejection | [Background removal Art joint testing](#background-removal-art-joint-testing) |
| Internal archive and startup after extraction | [Internal ZIP and runtime startup](WINDOWS_NATIVE_BUILD.md#internal-zip-and-runtime-startup) |

## Isolated native gates

For managed Orch compute, use the Orchestrator repository's `.sba/tests/Invoke-OtterNativeUi.ps1`
as described in its `docs/LOOM_COMPUTE.md`. The ignored `joint_desktop_loom` runs only
in a fresh LAN fixture. Check `route.json.nativeUi` alongside the task receipt, not as
evidence of a packaged tray click. Normal exit retains consent; revocation is a separate test.

Start with the unfiltered Windows Nextest inventory in [Pin interaction joint testing](#pin-interaction-joint-testing).
Use absolute paths to current test binaries, not the resident applications.
Use fresh local C: scratch directories for `TEMP` and `TMP` and record SHA-256.
Never put signing keys, control roots, login tokens or real screenshots in evidence.

- **First recognition.** Build `loom-daemon` (Debug). In a disposable directory
  under TEMP use Loom's CI test-key procedure (`loom-plugin.exe keygen`
  in Loom's `.github/workflows/ci.yml`), **not** release credentials.
  Use the same throwaway `test-only.json` for both Debug packages and catalog,
  publisher ID `neuro.official` only in this isolated trust store.
  Use `Build-LoomOcrCapabilityPackage.ps1` with resources matching the plugin lock
  and `Build-LoomCapabilityPackage.ps1` with `loom-text-translation-host`;
  place the complete outputs under `ocr/` and `text/`. For recovery, provide
  the reviewed llama.cpp CPU distribution under `llama/` and the catalog-pinned
  Qwen2.5 1.5B Q4_K_M GGUF. Use the plugin's `resources/ocr/fixtures`.
  The caller owns staging and disposal of the key and binaries.
  Expect a cancelled Apply with no copy, a retry with one intercepted UTF-16
  payload, then a fresh pin's toolbar **Recognize without copying** with zero
  writes and one current attachment qualified for sensitive-data review.
  Only the menu choice is injected; require one `ocr_review_without_copy=true`
  marker. This does not access the user's clipboard.
  Omitting `--model` does **not** test translation recovery.
- **Live components.** Use the runtime test EXE, the same-build packaged DLL,
  and a trusted earlier DLL with its independently recorded digest. This loads
  code: never pass an unknown DLL. Supply the `otter-native`, `otter-capture-ui`
  and `otter-relay-loom` library test EXEs together to also exercise synthetic
  region selection, selector hierarchy, edit/close and JPEG decode in each layout.
- **Paint.** Run each ignored measurement in its own process. Save the printed
  samples, not captures. The source is 3840×2160; compare the actual host size,
  DPI and scale reported by the probe (Windows can cap the window). Timings are
  synchronous message processing, including the idle timer for zoom. Compare
  both cumulative commit peaks and `peak_growth` per phase. Shrink/restore
  must not add half a 4K BGRA frame (16,588,800 bytes) to the prior peak.
  For opaque bordered previews verify `direct_framed` against `submits`.
  `wheel_dispatch_p95_us` excludes settle, but is not scanout latency.

```powershell
python -I scripts/tests/first-recognition.py --loom $loom --native $native --fixtures $fixtures --artifacts $staging --model $gguf
python -I scripts/tests/live-hook-package.py $runtime $currentDll $oldDll --old-sha256 $reviewedHash --native-test $native --capture-test $captureUi --relay-test $relayLoom
$suite = 'desktop::application::chrome::tests::window_tests::pin_lifecycle'
foreach ($case in 'isolated_500_pin_lifecycles','repaint::single_4k_pin_repaint','repaint::three_4k_pin_repaint') {
  & $native --exact "${suite}::$case" --ignored --nocapture --test-threads=1
  if ($LASTEXITCODE) { throw $case }
}
```

### Optional second Windows computer

Require permission on both computers, synchronized clocks, an already verified
SSH alias, Python and a logged-in standard session matching the peer user.
Only after explicit approval set `OTTER_PEER_INTERACTIVE=1`: each peer invocation
uses a temporary Limited, on-demand interactive task and unregisters it on exit.
Without that flag the SSH session itself needs DPAPI and graphics. Do not change
firewall, service accounts or timeouts to make a run pass.

Run from Otter in a dedicated shell. Set `$daemonTests` to the current
`loom-daemon` library test binary. Use an unused peer suffix for each build.
The SSH reverse forward is loopback-only for the ephemeral TLS device port;
no admin or MCP read credentials are sent to the peer. Assert **one** pass
per exact case (a zero-match Rust test invocation also exits successfully).

```powershell
$env:OTTER_NATIVE_TEST_EXE = $native
$env:OTTER_PEER_SSH = '<verified-alias>'
$env:OTTER_PEER_ROOT = 'C:/Users/Public/nas_home/AI/GameEditor/linshi/otter-joint-REPLACE'
$env:OTTER_JOINT_RECEIVER_LAUNCHER = (Resolve-Path scripts/tests/joint-peer.py).Path
$env:OTTER_PEER_INTERACTIVE = '1'
python -I scripts/tests/joint-peer.py --stage $native
if ($LASTEXITCODE) { throw 'peer staging failed' }
foreach ($case in @(
  'live_media_device_auth::otter_visual_native_joint_loopback',
  'live_media_device_auth::otter_visual_paired_sender_only',
  'live_media_device_auth::otter_two_pin_receivers_late_receipt_and_restart',
  'projection_http::native_joint::native_pair_text_snapshot_display_receipt',
  'projection_http::native_joint::native_pair_display_update_and_unlink',
  'local_art_http::live_native_held_input_disconnect',
  'local_art_http::live_h264_native_source_viewer_media_disconnect_recovery',
  'local_art_http::live_direct_native_joint_updates_and_revocation'
)) {
  $env:OTTER_PROJECTION_JOINT_DIR = Join-Path $env:TEMP ('projection-peer-' + [guid]::NewGuid().ToString('N'))
  $result = & $daemonTests --exact "tests::$case" --ignored --test-threads=1 --nocapture
  if ($LASTEXITCODE) { throw $case }
  $last = $result | Where-Object { $_ -match '^test result:' } | Select-Object -Last 1
  if (!$last -or $last -notmatch '^test result: ok\. 1 passed; 0 failed;') { throw $case }
  $result
}
```

Check that no owned task, tunnel or child survives. After checking paths and
ownership, remove only that run's staged files and synthetic settings. The
first case is a local control; the others require the peer for two-machine
evidence. Record roles, both builds, DPI, transport, receiver observations and
first failure as in the [results table](OTTER_LOOM_036_ACCEPTANCE.md).
This does not replace the ordinary UI checklist below.

The text case injects a synthetic multiline paste and explicit choices. It
checks the selected target, PNG text bytes, presented pixels, enabled copy
offer and exact copy source without invoking clipboard APIs. Acknowledgement
must change from `awaiting_confirmation` to `displayed` for the same unit;
editing the sender must leave revision 1 and its digest unchanged. For a
local control omit the peer variables and launcher and use a fresh directory.

## Layered pin joint testing

Use the `otter-relay-loom` **library test binary** (`$relayLoom`) for steps 1–2, not the host or resident application.
Check the names with `--list --ignored`, and require exactly one test per probe. Only the two ignored probes below use the real local Loom. Leave
the probe variable unset for ordinary tests. Missing discovery or permission is a blocked result,
not permission to read keys, modify the active instance or call Gateway directly.

1. In a separate PowerShell process set `$env:OTTER_LOOM_IMAGE_PROBE='read-only'`, then run
   `& $relayLoom --ignored --exact loom_image_task::probe::m0_inventory --nocapture`. Verify
   the active Loom identity and deployment beforehand. The fixed primary endpoint must be
   `http://127.0.0.1:4200`, listing `gemini-nano-banana-3`. Listing alone is not image permission.
2. Only with explicit approval for external inference and a matching image grant, set **one** of
   `send-one-edit`, `send-one-mask`, `send-one-reference`, `send-one-extract`, `send-one-layers`,
   `send-one-extract-and-fill` as the probe value. Run
   `& $relayLoom --ignored --exact loom_image_task::probe::m3_one_task --nocapture` once. The only scene
   is a source-defined red square and blue circle. Check for zero local outside-mask differences.
   Do not automatically retry on ambiguous delivery. Assess visual fidelity separately in the UI;
   this probe does not assert artistic quality, exact upstream mask use or provider cancellation.
3. Use a disposable workspace and no Loom for the offline pass. Drag a layer to an empty desktop spot,
   undo, redo, move it to another pin, edit that pin and verify that an attempted one-sided undo is
   rejected. Save, close and reopen with the resource directory intact. Edit a restored layer and compare
   the flattened PNG. Repeat on different monitor DPIs. Test covered/hidden markers independently in
   clipboard, export, device transfer and each AI input. Never send actual private screenshots.
4. Run each ignored `pin_layers_4k_1_flat`, `pin_layers_4k_3_layers`, `pin_layers_4k_6_layers`
   measurement in a fresh process, in that order, using the same build and private desktop.
   Record source and actual HWND dimensions, DPI, process memory, save/restore and synchronous
   movement/zoom timings. These are not GPU frame or physical input measurements.
5. To verify the actual EXE across launches, use the SHA-256 from the independent package
   check, **not** the library-test digest. Run on a local C: desktop with a fresh scratch path:

   ```powershell
   python -I -B scripts/tests/native-layered-session.py --exe $extractedExe --sha256 $expectedExeHash --evidence-dir $freshDirectory
   ```

   Five isolated launches must preserve all profile bytes: manual restore, restart checkpoint,
   rejection of a damaged hidden layer, rejection of a missing resource, then recovery with the
   original bytes. The two hidden HWNDs exercise signed placement and device recreation.
   The manifest is synthetic; this does not demonstrate physical input, a real crash or mixed DPI.

## Visual context joint testing

Use the Windows Otter workspace inventory below to identify the library test
EXE containing `desktop::loom_mcp_push_entry::tests::loom_visual_sender_joint`.
In the independent Loom checkout, run:

```powershell
$env:OTTER_NATIVE_TEST_EXE = '<absolute path to the Otter library test EXE>'
cargo test --locked --offline -p loom-daemon --lib tests::live_media_device_auth::otter_visual_native_joint_loopback -- --exact --ignored --nocapture
```

The two processes use temporary state and synthetic pixels only. Verify both
receipts, denial with screen-only scope, non-consuming listing, exact PNG
digest and solid redaction, and one winner for simultaneous burn reads. This
exercises loopback HTTP and a paired, pinned HTTPS device, not a physical LAN.
Run the separate dialog, stale OCR, invalid receipt and inbox expiry tests too.
For manual acceptance, cancel before confirmation and check the inbox stays
empty, then send to a second machine and verify the selected Loom and lease.

## Pin interaction joint testing

On Windows, run `cargo nextest list --locked --offline --workspace --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml --profile ci` from Otter. Locate the native library test binary containing the ignored test `desktop::application::pin_interaction_joint::loom_pin_interaction_receiver_joint`. Use that checkout's absolute test EXE path in Loom:

```powershell
$env:OTTER_NATIVE_TEST_EXE = '<absolute path to the Otter library test EXE>'
cargo test --locked --offline -p loom-daemon --lib tests::live_media_device_auth::otter_pin_interaction_native_joint_real_https -- --exact --ignored --nocapture
```

The fixture pairs a synthetic device over loopback HTTPS, applies `copy-and-close` and
`forceRedaction=true`, checks the published profile and matched receipt, then starts another
receiver with the same profile. It rejects writes for a different device or earlier receiver
generation. The sibling `otter_two_pin_receivers_late_receipt_and_restart` checks that the
second device retains its own policy across a delayed acknowledgement and restart.
No product credentials, real clipboard or physical desktop are used. Loom's `pin-interaction`
Chromium suite separately checks the settings card and its pending, expiry and applied states.

## Two-machine acceptance

Use the same current Otter version on two Windows computers, with current Loom running on at least
one. Leave real workspaces unchanged and use disposable test pins. Do not expose user screenshots,
invitations, tokens or private keys.

1. [Enable the Loom LAN connection](../features/LOOM_CONNECTION.md#lan-discovery-connection-codes-and-approval).
   Confirm that the other computer can reach the selected address and both ends are paired and approved.
   The test device should be selectable on the sender; choose the Accept receiving policy.
2. On the sender, open pin settings → Projection → Devices, select the receiver and confirm.
   If the state is Waiting, confirm that it eventually becomes Received. Inspect the actual receiver pin
   and edit the source to verify updates. Use a new pin to test Automatic, then separately check how
   Reject and Pause affect new deliveries versus existing projections.
3. Import another source through a QR code or link, then check updates, restart recovery, unlinking
   and retention of the final image. Do not reuse an already consumed invitation to bind a second device.
4. Confirm that disconnecting makes the device offline, that a manual disconnect survives restart,
   and that reconnecting reuses the original device rather than creating duplicates.

Record ordinary-menu, multi-monitor, mixed-DPI, physical-input, cross-machine and real public-network
results separately. Include versions and artifact digests for both ends, sender/receiver roles,
the first missing state and sanitized logs. Reporting only Connected or sender-side counts is insufficient.

## Account PNG joint testing

Use `scripts/tests/account-projection/run.py` to build a test program from current Otter source
and create a separate run directory.

Prerequisites: Windows, Python 3.11+, Node, the Rust MSVC toolchain, a Windows resource compiler,
running Docker with Linux containers, and current Otter, Loom and Platform source.
First run `npm ci` in Platform and `cargo build --locked -p loom-daemon` in Loom.
Their business implementations are reused from their own repositories; this entry point
neither copies server implementations nor introduces dependencies.

Run from the Otter root, adjusting the example paths and IP for your machine:

```powershell
python -B scripts/tests/account-projection/run.py `
  --loom-repo ../Loom `
  --platform-repo ../Platform `
  --daemon ../Loom/target/debug/loom-daemon.exe `
  --lan-host 192.168.1.20 `
  --evidence-root .tmp/account-projection `
  --rc 'C:/Program Files/LLVM/bin/llvm-rc.exe'
```

`--lan-host` must be a LAN IPv4 address that this machine can bind. `--cargo-target-dir` optionally
selects a reusable Cargo cache; otherwise Cargo's default configuration applies. Omit `--rc` if
the resource compiler is already configured. Every run asks Cargo to check current Otter source,
resolves the actual test artifact and freezes that run's test EXE; historical Otter test EXEs are not accepted.
The caller must build and supply `--daemon` in advance. The runner records its digest but does not build
Loom or prove that the EXE matches current source in `--loom-repo`; retain separate Loom build-provenance evidence.
The first build may be slow; the output directory is printed at the start. Exit code 0 means both
the joint workflow and cleanup succeeded. `evidence.json` is written only after business checks and
cleanup of the local HTTP service, Redis client and both Loom instances succeed. The outer Redis
container is still cleaned up by the Python runner; check `redis-cleanup.json` and the overall exit code separately.
`artifacts.json` records both EXE digests, and logs retain actual failures.

The runner owns a randomly named, non-persistent, loopback-only Redis container and two isolated
Loom instances. Account approval uses two distinct synthetic users. The eight-step Otter Application
flow runs on a private desktop that is never switched to the foreground. Each actor keeps the same
profile for device identity, TLS trust and workspace across steps and restarts.
The outer runner reuses the repository's Win32 Job owner to reclaim this run's child-process tree
on failure or timeout. At completion it removes only this run's Redis container and temporary Loom
profiles, retaining Otter profiles, raw results and logs for diagnosis.
Tests do not read real accounts or workspaces. Output contains synthetic device details and should not be committed.

This entry point verifies the v2 PNG lifecycle between two Loom instances on one physical machine.
It does not replace two-machine, Live, ordinary desktop-menu, or real OAuth/public-network acceptance.
Check historical acceptance receipts against Git history and their original artifacts; they do not prove
that current code passes.

## Color-transfer Art joint testing

Run from the Otter root, using the same unchanged, trial-signed ZIPs used for the Loom store test:

```powershell
python -B scripts/tests/loom_color_transfer_joint.py <daemon> <process.zip> <color-transfer.zip> <trial-public-trust.json> <otter-test-exe>
python -B scripts/tests/loom_color_transfer_joint.py --case color-transfer-full <daemon> <process.zip> <color-transfer.zip> <trial-public-trust.json> <otter-test-exe>
```

Replace the placeholders with local paths. The test executable must include the ignored
`installed_loom_color_transfer_commits_native_png` test. Supply the `trial-only-` publisher's
public trust JSON, not a signing key. The runner installs both ZIPs with `require_trusted`
in an isolated Loom profile and prints the evidence directory under `linshi`.

The default case verifies HLSL and LUT delivery and a native D3D11 shader run that commits a PNG
with matching RGBA at zero strength. The full-strength case uses a separate blue reference and
checks that the visible pixels change toward blue, alpha is preserved, and the native display
buffer has the expected color direction. Each `receipt.json` records strength, ZIP and executable
hashes, a single successful `loom_hook_v1` run, and Bridge shutdown. The full-strength result's
RGBA values are in `otter.log`. Neither case verifies binary provenance or foreground preview.

## A/B compare Art joint testing

Use the same isolated runner and Process ZIP, substituting the unchanged A/B compare Art ZIP:

```powershell
python -B scripts/tests/loom_color_transfer_joint.py --case ab-compare <daemon> <process.zip> <image-ab-compare.zip> <trial-public-trust.json> <otter-test-exe>
```

The test executable must include the ignored `installed_loom_image_compare_binds_native_wipe`
test. The runner installs both trial-signed ZIPs. On a private desktop it adds the Art
from A, then sends B's drag to the expanded second input label through the real port
windows. It checks that one successful `loom_hook_v1` run commits the single formal output.
Otter must bind those exact pixel buffers on the original Art pin and accept divider
drag messages without changing the execution result. This uses synthetic input,
not a physical foreground drag.

For the opt-in desktop check, run the same command with `--case ab-compare-foreground`
from an interactive Windows session, using a current Otter test executable.
Confirm the Art pin itself shows both magenta and cyan without opening a menu.
Drag the bottom guide inward and verify that the preview switches to top/bottom
and the vertical guide parks at the right edge. Then drag that vertical guide to
the left quarter and release, then to the right quarter and release. Verify that
the horizontal guide parks at the bottom, and observe the pin directly.

The fixture does not inject input or grant itself foreground. It observes split
changes on the original pin and reuse of both input buffers (or times out); verify
axis changes and guide placement visually.
`receipt.json` must show `foregroundWipeObserved: true`, one successful `loom_hook_v1`
run, and `bridgeStopped: true`. Record the operator's visual result separately; this
fixture is not a substitute for installing an official package from the online store.

## Image compression Art joint testing

```powershell
python -B scripts/tests/loom_color_transfer_joint.py --case compression <daemon> <process.zip> <image-compress.zip> <trial-public-trust.json> <otter-test-exe>
```

Use an Art ZIP declaring `encodedFileOutput` and a test executable containing
`installed_loom_compression_saves_original_png_and_jpeg`. Otter executes the installed Art for
two synthetic image inputs, checks the real menu contains the dedicated save action, and saves
using that action's file writer without opening a foreground dialog. The runner compares both
files byte-for-byte with Loom's direct execution on matching graph snapshots and checks the
plugin's byte counts. Foreground menu selection and the save dialog are separate acceptance.

## Image Search Art joint testing

Build the native library test executable with the default CI profile and locate
`installed_loom_image_search_keeps_selected_formal_image` using `cargo nextest list`.
Run Loom's `scripts/tests/Test-LoomSampleArtInstallExecution.ps1` with the current
Art, MCP and framework artifact roots and pass that exact executable as
`-OtterImageSearchTestExecutable`. Set `TEMP` and `TMP` to the configured scratch directory.
The isolated Loom instance supplies the catalog and Bridge; the isolated MCP serves three
queries via a Brave-compatible fixture. The hidden Application must publish A initially,
then B despite the reordered list, and keep the last good formal output unchanged when
B disappears. The separate Loom-only run checks the stale-candidate reason; the native
UI intentionally does not display raw provider errors. This test neither contacts Brave nor
uses the original signed ZIPs unchanged, and does not qualify as a foreground click.

## Background removal Art joint testing

Run from the Otter root with the Cloud API framework ZIP and the background removal Art ZIP:

```powershell
python -B scripts/tests/loom_color_transfer_joint.py --case background-removal <daemon> <cloud_api.zip> <custom-remove-bg-cloud.zip> <trial-public-trust.json> <otter-test-exe>
```

The test executable must include `installed_loom_background_removal_commits_transparent_png`.
The runner installs the unchanged trial-signed framework. It creates a separate unsigned Art
fixture that points at a private loopback HTTP server, and allows it only in the isolated
test profile. It uses a synthetic credential and three synthetic pixels. No real provider
is contacted and no installed profile or original ZIP is changed.

The first request checks the credential and multipart image, and the formal Otter output
must preserve alpha values `0`, `117`, and `255`. The second receives HTTP `403`; Otter must
show its generic failure and retain the prior output pixels and commit stamp. The receipt
records both Loom run states and Bridge shutdown. This tests the installed execution and
output path, not Photoroom segmentation, official signatures, or foreground interaction.

## Desktop regressions

- Ordinary capture produces an image on release without affecting existing pins, dragging, saving or reopening.
- Open the edit strip, settings strip and parameter panel in turn. During dragging, auxiliary controls
  follow the window without losing focus or uncommitted settings.
- Verify OCR, translation and Art with currently authorized Loom. Revoked catalog entries must not leave
  old actions usable. Record real desktop, mixed-DPI/multi-monitor, IME and long-running stability results;
  do not mark untested scenarios as passed.
