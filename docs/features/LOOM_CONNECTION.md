# Shared Loom connection

## Connection and approval

The Loom row in pin settings shares its state across all pins. When disconnected, choose Connect
and enter one HTTPS service address and an optional connection code, or select a service from
the Loom menu. The address may contain an IP or hostname and a port, but no username, password,
path, query or fragment. The current native dialog has no LAN-target or history list.
The local manifest's HTTP administration endpoint is only for local discovery and registration;
it is not a Device service address accepted by this field.

After submission, Otter validates TLS and Loom identity. Initial remote registration follows
Loom's connection-code and approval policy. The state becomes Connected and the button changes
to Disconnect only after obtaining a device-signed Device session, checking the Loom ID in the
account response and successfully installing the session. Awaiting approval is not a successful connection.
Reconnecting with a saved `deviceId` only requests a signed session; revocation or failed renewal
does not automatically re-register the device.

Closing the address dialog or settings panel does not disconnect. To stop a submitted connection,
choose Disconnect or Cancel Request and Clear Local Session in the Loom menu. This stops the
local connection and attempts to revoke the server session, without deleting device identity or
pairing records. Failure to confirm offline status is reported separately, not presented as
a server-confirmed disconnect.

## Automatic connection and renewal

Explicit remote connection details are stored in one `loom-remote.json`, containing the address,
Loom ID, public certificate and optional `deviceId`, not a multi-target history. Manual connection
or cancellation intent is stored as `paused` and `origin` in `loom-autoconnect-paused.json`.
Neither file stores connection codes, private keys or session tokens.

Startup reuses the saved target and current device identity. With neither remote details nor
an explicit selection, it still tries the local Loom manifest. Manual cancellation persistently
pauses automatic connection across restarts. Selecting a service again, renewing through the menu,
or reimporting connection details clears the pause. Invalid configuration is reported as an error,
not used to guess a different target.

Automatic renewal is scheduled 60 seconds before the server-provided session expiry, with at least
one second before the next attempt. Pending approval and retryable failures use 2, 4, 8, 16 and
30-second backoff, then remain at 30 seconds. Explicit device rejection stops automatic retries;
resolve permissions in Loom before reconnecting. Canceled old tasks cannot install late results,
and no replacement session is issued until the disconnect task finishes.
This is the Device session lifecycle, not Loom's separate 30-second connection lease.

Device connections and the local Art/extension bridge are separate paths. Otter consumes Loom's
authorized capability catalog rather than providing its own marketplace. Connected does not imply
that remote execution, shared memory or every specialized capability is available.

For signed Local Art JSON actions, the native transport acknowledges a verified terminal
reply on its original session. Current Loom can release that result without allowing the
call to execute again. This housekeeping request does not retry the action, extend its
authorization, or affect image and confirmation flows.

An online Local Art panel that only uses its own `art-action:` services can
refresh its short execution ticket without resetting the panel. Otter does
this between operations on the original Device session, and Loom rechecks
the current package and consent. Revocation or a failed refresh stops the
panel. The refresh does not extend an existing Live attachment or carry the
panel over to a replacement Device session.

When a pin creates a connected Art pin, each axis of the new window starts at
the larger of the source window's physical size and the minimum (`320 × 240`).
This does not resize the source, resample its image, or change existing Art pins.
The host's physical window limits still apply.
If an automatic workspace save is in flight, Otter keeps the Add Art request
and resumes it after the save completes, provided the original pin and catalog
are still current.

To disconnect a wire, drag its connected input anchor away from the pin and
release on empty workspace space. Starting from the output does not detach
existing wires. Releasing over a non-port control or cancelling the drag leaves
the wire intact.

Image A/B Compare declares `metadata.capabilities.preview = "image-wipe"` and an
ordered `imageWipeInputs` pair of declared image inputs. Connecting the second
image starts a run when upstream execution and source notifications are enabled.
After success, the Art pin previews those exact inputs and exposes a single
`output` port: a fixed left/right 50/50 composite. The pin shows both a vertical
and a horizontal guide. Drag the vertical guide for left/right comparison or
the horizontal guide for top/bottom comparison. Only the dragged axis controls
the preview; the other guide parks at the right or bottom edge, ready to drag
without opening a menu. Dragging does not change the formal composite or rerun
the Art. Starting another run or rewiring an input retires the preview. Editing or
minifying uses the ordinary display. Legacy `imageWipeOutputs` packages can
still preview their two frames but do not expose them as new connection ports.

When a Loom Art delivers an original PNG or JPEG as a formal encoded-file output, right-click
the node and choose **Save Art result as-is…**. This saves the exact returned bytes to a new
file. The regular **Save** command still exports the rendered image, including selected edits
and export options. The original-file action is available only for the current completed result;
it does not restore an original file when reopening a workspace.

A candidate-producing Art can declare the string parameter `result_candidate_id` with
`widget: "candidate"` and attach a distinct `id` to each `image.candidates` entry.
Otter sends the clicked ID once on the current execution; it is not editable, linkable,
or saved in the workspace. A card with a missing, invalid, or ambiguous ID cannot
run in this mode. It is the Art's responsibility to return only the chosen result or
report that it disappeared. The thumbnail is not a formal output. Older Arts that
only declare `result_index` retain positional selection.

## LAN discovery, connection codes and approval

In Loom's Otter Connection settings, enable Allow LAN Connections, select a local LAN IPv4
address and port (default `8766`), then enter the HTTPS address displayed by Loom into Otter.
Supply a connection code only if Loom requires one. Loom policy determines whether initial
registration is approved automatically.

For a private/loopback IPv4 address not found in saved details or the local manifest, submission
starts listening on UDP `49779` for up to four seconds. Only discovery packets whose source IP
and `endpoint` match the selected target are accepted. Their public certificate is then used
for actual TLS and Loom ID validation. Opening the dialog does not start continuous scanning.
Both computers must be reachable, and firewalls must separately allow the TCP service port
and UDP discovery; TCP reachability does not prove successful discovery.
Other addresses use public TLS trust roots. Manually entering a hostname does not bypass certificate validation.

Initial LAN certificate acquisition relies on a trusted network and does not defend against an
active man-in-the-middle during first pairing. Subsequent connections to the same origin reuse
saved details and revalidate TLS and Loom ID, without replacing trust from new broadcasts or
modifying system root certificates. For preconfiguration without UDP, use trusted public
connection details as described below.

The LAN endpoint is disabled by default and separate from local administration. Its restricted
routes cover device authentication, display-language reports, projection, Surface, wall, local Art HTTP,
managed Orch compute (`POST /v1/otter/orch-compute`) and authorized Live media WebSocket
(`/v1/live/media`). This does not expose administration APIs or the local
bridge; every operation still requires its own authorization checks.

## Managed Orch compute

This development feature is off by default. On the computer running Loom, use Loom's own
executor. On another Windows x64 computer, run native Otter **without elevation**. Pairing,
importing connection details or allowing projection does not grant compute access. To detect
duplicate hosts, Otter sends Loom a hash of the Loom ID and the `C:` volume GUID, not the
raw GUID. This is a conflict check, not hardware attestation.

1. On the Loom computer, configure the Orch uplink, trusted HTTPS package source
   (`LOOM_ORCH_PACKAGE_ORIGIN`) and publisher public key (`LOOM_ORCH_PACKAGE_KEY`).
   Loom alone contacts the package source and owns the Hub credentials. Otter exchanges
   control messages and package chunks with the selected Loom over Device HTTPS; it does
   not fall back to a direct Hub or package download. Loom's own executor need not be enabled.
2. Before launching Otter, set `OTTER_ORCH_PACKAGE_KEY` from an independently trusted
   copy of the same publisher's **public** Ed25519 key (32 raw bytes, standard padded
   Base64, 44 characters). Do not use a private key, a pairing code or a key from a
   package offer. A missing or invalid key prevents activation, including from cache.
3. Connect to the intended Loom and complete normal Device approval. In the tray menu,
   open **Loom · Orch compute** → **Allow signed installation, builds and tests…**.
   Check the Loom address, select a dedicated local `C:` **parent** of trusted projects
   and choose **Authorize this Loom**. No separate Orch pairing code is needed.
   Build scripts run as your Windows user, not in a sandbox. The grant covers the parent,
   not a frozen list of projects: future subdirectories may also be discovered.
4. On the Loom computer, go to **Orch local compute → Orch compute on Otter devices**,
   select the device and confirm **Enable**. Or use `loom orch otter-status` and run
   `loom orch otter-enable <hostId>`. This also adds the device to the shared list.
   Check `status` for `connected` and `herdr` for session availability; `online` and
   `enabled` alone do not indicate a ready executor. `loom orch otter-update <hostId>`
   requests an update.

Compute has a stricter network boundary than ordinary Device connections. Before sending
a compute request, Otter checks **every** address pinned by the Device HTTPS client,
without resolving the hostname again. Only private IPv4, unique-local IPv6, link-local
and loopback addresses are allowed. IPv4-mapped IPv6 addresses use the IPv4 rules. A
single public address, even in a mixed list, blocks compute. This check does not sandbox
network access by project code. If Loom reports `awaiting_consent`, check the Otter
build, local grant and LAN connection; Loom has not seen a current authorized poll.

Keep the project parent and Otter profile separate: neither can contain the other. The
parent must have a subdirectory, at most 4,096 direct entries and no direct reparse points.
Do not use network paths or junctions. **Allow Herdr sessions…** is a separate grant
to start and resume sessions, including writes allowed by the selected configuration.
Choose a regular UTF-8 `.toml` file (1–65,536 bytes) on `C:` outside both the projects
and the profile. Otter pins its SHA-256 digest. Use **Revoke Herdr access** before editing
it, then review and authorize it again. This leaves basic build and test access in place.

The profile's `loom-compute.json` holds one grant for the selected origin, Loom ID and
Device ID. A new grant replaces the previous one. Windows DPAPI protects the integrity
check for the user and profile, not the visibility of the stored paths. Otter checks
the project directory identity and optional config digest again on reconnect. A normal
restart can restore compute only after a matching signed session returns.

On normal Device renewal, the desktop passes a later-expiring lease for the same scope
to the running worker. It switches credentials between polls, not during a request, so
renewal alone need not restart the executor. Loom accepts a replacement only while both
sessions are valid and the device key and session epoch still match. Expiry, connection
loss or a permission change can interrupt work. Disconnecting pauses automatic connection.
Disconnecting, switching Loom or exiting stops the worker without erasing the saved
grant. A stop cancels the current compute lease and discards any pending replacement.

Choose **Revoke compute access** in the same menu to stop the worker and clear local
consent without unpairing. If saving fails, retry before restarting: a grant still on
disk may be restored. On the Loom computer, `loom orch otter-disable <hostId>` separately
withdraws the offer and unshares the device; it does not erase Otter's consent. Disable
there first if the Otter menu is unavailable. Revocation does not uninstall cached executables.

Otter verifies the `orch.loom-node.v1` signature, `windows-x86_64` target, version,
size (up to 64 MiB) and SHA-256 before running code from the profile's `orch-compute/`
cache. A partial download, downgrade or conflicting build of the same accepted version
cannot replace a working node. Otter probes the candidate with `--otter-probe` before
draining an active node, waits for idle and launches `--otter-managed` over private
pipes. The new version becomes known-good only after the node reports its connection.
If activation fails, Otter can restore a still-valid known-good build.

## Importing public connection details

Use this for a shared-Loom setup where one computer runs both Loom and Otter and another runs
only Otter. On the Loom computer, export from the Otter repository root to a local directory
that **does not yet exist**:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/loom-connection/Export-LoomConnection.ps1 -OutputDirectory .tmp/new-connection
```

Export reads public identity from `http://127.0.0.1:8765` by default. Use `-LocalLoom` for another
numeric-loopback HTTP endpoint. Loom must already allow LAN connections. Output contains the
address, Loom ID, public TLS certificate and import scripts; it does not read or copy
administration tokens, private keys or device identity.

Place the output directory beside the Otter package's `payload` directory on the receiver's
local `C:` drive. Exit Otter instances using that profile, then double-click `Connect-Otter.cmd`
in the output directory. After import, the script launches the adjacent `payload/otter.exe`;
errors return a nonzero code and leave the terminal open.
The default profile is `%LOCALAPPDATA%/OtterNative`, or `OTTER_NATIVE_PROFILE_DIR` when set.
`loom-remote.json` and `loom-autoconnect-paused.json` are backed up individually only if they exist;
the whole profile is not backed up.

The standalone import command supports `-ConnectionFile`, `-ProfileDirectory` and optional `-Executable`.
Connection files must be UTF-8 and at most 40 KiB; a Loom ID is `loom-` followed by 64 lowercase
hexadecimal characters. Import establishes connection intent only, not device approval or proof
of an actual connection. Once the initial device is approved under Loom policy, Otter connects
using the backoff and renewal rules above. Import only trusted files. If the target or certificate
changes, export again from the correct Loom; do not copy `loom.json`, `device-identity.json`
or an entire user profile.

## Focused verification

Loom can also request a display-language change for one connected Otter device. This uses the
authenticated Device receiver and does not grant general settings or filesystem access.
See [display language](DISPLAY_LANGUAGE.md) for request lifetime, revision conflicts and receipts.

- Native connection and pause state: `loom_local_connection_tests.rs`, `application_loom_connection_tests.rs`
  and adjacent tests for `application_loom_preference.rs`. Tests for `device_authorization_dialog.rs`
  cover input-dialog behavior.
- Managed compute: `test(loom_compute)` covers desktop consent and worker fixtures.
  `joint_real_loom` is ignored by default and requires the isolated joint harness.
  These tests are not a release, interactive desktop acceptance or a physical three-machine test.
- Import-script contracts: `scripts/tests/Test-LoomConnectionImport.ps1`, using a fresh test output directory.
- For real Loom service fixtures, see [joint testing](../development/JOINT_TESTING.md). Diagnose
  connections in order: selected address, discovery port, certificate and Loom ID, device approval,
  then session. Receiving policy is not a substitute for connection diagnosis.

These checks do not replace actual pin dialogs, physical-network discovery or manual user acceptance.

### Device pairing and local text commands

The device row in pin settings is for projection. The row below reports which
commands the **local** Loom extension bridge offers for a sticker with an image.
Hover over it for the next step. Unknown means no local catalog yet, not that
a package is missing. Check Capabilities in Loom on this PC: verify the source,
package version and digest, approve only the permissions you want, then enable.
Pairing another device neither installs plugins nor routes OCR to that device.
Translation may need OCR first if no recognized text is available. A listed
command does not guarantee inference; check the translation model separately.

### Paired does not mean authorized to share a pin with an AI

- **Copy PNG path** writes a managed local file and copies its path. This action
  does not upload anything. An application with file access may still read it.
- **More copy → Copy MCP reference** requests a reference without opening a push
  dialog. It has no default shortcut. Set one under **Shortcuts → Pin operations**.
- The separate **Send to Loom MCP** dialog previews a flattened PNG. Check the
  selected local or certificate-pinned remote Loom, retention, optional note
  and optional verified OCR. Edited pixels invalidate stale OCR evidence.
  Cancel before confirmation to send no image. Pairing is **not** consent.
- Confirming authorizes one POST to `/v1/otter/mcp-visual-context`. Otter checks
  the Loom identity, image digest, handle and expiry before offering the handle
  for copying. A lost receipt does not trigger replay or prove non-delivery.
- Any MCP client on that Loom with `otter:visual-context:read` can list handles
  and note previews without consuming them; `screen:read` alone is insufficient.
  A handle is not a private slot for one AI. Choose a 15-minute or one-hour
  lease, or burn on first read. Expiry and burning prevent further server reads;
  neither they nor cancellation can recall copies already received.

See [visual context joint testing](../development/JOINT_TESTING.md#visual-context-joint-testing).
