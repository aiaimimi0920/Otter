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
routes cover device authentication, display-language reports, projection, Surface, wall, local Art HTTP and authorized
Live media WebSocket (`/v1/live/media`). This does not expose administration APIs or the local
bridge; every operation still requires its own authorization checks.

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
in the output directory. After import, the script launches the adjacent `payload/otter-native.exe`;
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
