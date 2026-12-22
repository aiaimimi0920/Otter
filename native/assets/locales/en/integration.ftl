integration-acknowledge = OK
pin-ai-title = AI image editing · Local Loom
pin-tab-settings = Common
pin-tab-layers = Layers
pin-tab-node = Node
pin-node-port-in = In
pin-node-port-out = Out
pin-node-bool-on = On
pin-node-bool-off = Off
pin-node-eye-shown = Shown on endpoint rail (click to hide)
pin-node-eye-hidden = Hidden from endpoint rail (click to show)
pin-scene-root = Pin
pin-layer-detach = Detach
pin-layer-merge = Merge
pin-layer-delete = Delete
pin-layer-menu-detach = Detach to new pin
pin-layer-menu-copy = Copy to new pin
pin-layer-menu-merge = Merge layers
pin-layer-menu-merge-all = Merge all layers
pin-layer-menu-delete = Delete layer
pin-layer-menu-unlink = Unlink source
pin-layer-merged = Merged layer
pin-layer-base = Original image
pin-layer-source-link = Source link
pin-layer-imported = Imported image
pin-layer-background = Generated background
pin-layer-conflict = The pin or its destination changed. No changes were applied. Undo later edits on both pins first.
pin-layer-boundary = Keep at least one layer in the pin. Use Ctrl-drag to copy the last layer.
pin-layer-clipped = Part of this layer is outside the canvas. Move it inside first, or Ctrl-drag to copy the visible portion.
pin-layer-empty = No visible pixels here. Select a visible layer or a different area.
pin-layer-overlay = This layered pin has a crop or annotations. Undo the overlay before moving its layers, or copy its visible image to a new pin.
pin-layer-recycle-menu = Cannot recycle layers · Save the session, then press Esc to close
pin-layer-recycle-blocked = The recycle bin cannot preserve editable layers. This pin is still open. Save an editable session before closing it.
pin-ai-mode = Choose an operation
pin-ai-edit = Free edit · whole image
pin-ai-mask = Precise edit · selection
pin-ai-reference = Blend references · free edit
pin-ai-extract = Extract to new pin
pin-ai-layers = Separate into layers
pin-ai-fill = Extract and fill background
pin-ai-prompt = Instructions · use Ref 1, Ref 2…
pin-ai-main = Main
pin-ai-ref = Ref
pin-ai-add = Add reference
pin-ai-pick = Pick a pin
pin-ai-picking = Click another visible pin to add it. Right-click to cancel. No screen capture.
pin-ai-up = Move up
pin-ai-remove = Remove
pin-ai-back = Back
pin-ai-new = Adopt as new pin
pin-ai-review = Review first
pin-ai-send = Confirm sending…
pin-ai-next = Checked · next
pin-ai-compare = A/B
pin-ai-blink = Blink A/B
pin-ai-stop-blink = Stop blinking
pin-ai-layer-only = Layer shown at left only. The pin shows the original. Select After for the composite.
pin-ai-before = Before
pin-ai-after = After
pin-ai-layer = Layer
pin-ai-adopt = Adopt result
pin-ai-settings = Settings
pin-ai-risk = Experimental · May use internet and incur charges.
pin-ai-configure = Open Loom → Settings → AI Models → Otter Images. Configure the API gateway and model, enable image access for local Otter and allow each operation. Reopen this dialog to check again. Local layers work without Loom.
pin-ai-choose = Choose a mode and enter instructions. Only Precise edit uses the selection.
pin-ai-text-limit = Enter instructions up to 4096 UTF-8 bytes.
pin-ai-ref-invalid = Choose a different, available pin within the reference limit.
pin-ai-ref-required = References require Blend or Precise edit. Blend needs at least one reference.
pin-ai-offline = Local Loom image service unavailable. See Settings.
pin-ai-denied = Image permission or model unavailable. See Settings.
pin-ai-sensitive = Sensitive data detected. Redact the source or revise the text, then start again.
pin-ai-invalid = The task or result failed validation. Nothing was adopted.
pin-ai-limit = Image, reference or memory limit reached. Try a smaller image.
pin-ai-unknown = Task status unknown. No duplicate request was sent. Check Loom.
pin-ai-stopped = Stopped waiting. Provider cancellation is not confirmed.
pin-ai-timeout = Timed out. Provider cancellation is not confirmed.
pin-ai-failed = Image task failed. Check Loom. Nothing was adopted.
pin-ai-review-mask = Review the full image and mask. Cyan = editable. All visible pixels will be sent.
pin-ai-review-one = Check this image for sensitive content. Go back or cancel if unsure.
pin-ai-review-visible = Check the image and its position in the list. All visible content will be sent.
pin-ai-running = Waiting for Loom. Cancel stops waiting but may not stop provider charges.
pin-ai-generated = AI-generated background. Inspect each layer before adopting. Cancel discards all.
pin-ai-ready = Preview on the pin. Switch or blink to compare. Cancel leaves it unchanged.
pin-ai-private = Forced redaction: I reviewed each image, the selection and instructions for sensitive data.
pin-ai-standard = Forced redaction is off. Each selected image is sent in full, even with a mask.
pin-ai-confirm =
    Send these visible pin images and instructions via local Loom?
    Gateway: { $gateway }
    Model: { $model }
    Operation: { $operation }
    { $images }
    Instructions: { $prompt }
    { $privacy }
    Model support is unverified. The gateway may forward data to the internet and charge for the request. Cancel may not stop charges.
ai-bundle-copy = Copy AI context bundle…
ai-bundle-private = Copy private AI bundle…
ai-bundle-details = Copy JSON with a local flattened PNG path, size, annotation text and coordinates, verified OCR when available, and capture details including any recorded app name and window title? Annotation text can include covered content. Nothing is uploaded. Only paste it where you intend to share these details.
ai-bundle-private-details = Copy local JSON with the reviewed PNG path and size, without OCR text or annotation details? The options below apply only to this copy. Nothing is uploaded.
integration-copy-failed = Copy failed
integration-copy-retry = Click the text again to retry.
integration-extension-incomplete = Extension action did not complete
integration-extension-retry = Check the Loom connection and extension status, then retry.
integration-translation-incomplete = Translation did not complete
integration-translation-retry = Check the recognized text, translation capability and AI model in local Loom, then retry.
integration-ocr-incomplete = Text recognition did not complete
integration-ocr-retry = Check the image and OCR permissions in local Loom → Capabilities.
integration-extension-capability = Extension capability
integration-extension-view-unavailable = Extension view unavailable
integration-extension-data-unavailable = Extension data unavailable · { $type }
integration-action-completed = Action completed
integration-tile-wait-display = Otter Tile · Waiting for a display
integration-tile-draining = Otter Tile · Releasing output
integration-art-text-not-committed = Art text edit was not committed
integration-art-editor-unavailable = Art text editor is unavailable
integration-art-options-unavailable = Art options menu is unavailable
integration-art-form-not-committed = Art form was not committed
integration-art-field-unchanged = Local Art field was not changed
integration-art-slider-stale = Art slider view is stale; no change was committed
integration-art-slider-unchanged = Local Art slider was not changed
integration-art-scrollbar-incomplete = Art scrollbar action did not complete
integration-art-scroll-incomplete = Art scroll did not complete
integration-art-keyboard-field-uncommitted = Art keyboard field was not committed
integration-art-keyboard-budget = Art keyboard visibility search exceeded its budget
integration-art-keyboard-unavailable = Art keyboard navigation is unavailable
integration-art-keyboard-reveal-incomplete = Art keyboard reveal did not complete
integration-art-keyboard-control-unavailable = Art keyboard control is unavailable
integration-art-click-uncommitted = Art click was not committed
integration-art-action = Art action
integration-risk-low = Low
integration-risk-medium = Medium
integration-risk-high = High
integration-stop-output = Stop output
integration-tile-started = Otter Tile · Output started
integration-tile-start-failed = Otter Tile · Output failed to start
integration-tile-approve = Otter Tile · Approve this device in Loom
integration-tile-authorized = Otter Tile · Device authorized
integration-tile-authorization-failed = Otter Tile · Device authorization failed
integration-tile-wait-authorization = Otter Tile · Waiting for device authorization
integration-tile-authorization-not-started = Otter Tile · Authorization task did not start
integration-request-pairing = Request device pairing
integration-wait-approval = Wait for approval
integration-renew-authorization = Renew authorization
integration-start-output = Start output
integration-close-identification = Close identification · Escape
integration-surface-activating = Surface is activating
integration-surface-inactive = Surface windows are inactive
integration-surface-closed-pending = Surface windows are closed; attachment status is pending
integration-attachment-retained = An attachment record already exists; duplicate mount result retained
integration-mount-unconfirmed = Mount result is unconfirmed; recovery evidence retained
integration-javascript-expired = JavaScript resources or credentials have expired
integration-run-capability = Run selected capability
integration-refresh-live-projections = Refresh Live projections
integration-collaboration-not-established = Collaboration is not established
integration-refresh-targets = Refresh delivery targets
integration-cancel-group-stop = Cancel unaccepted group stop
integration-cancel-send = Cancel current send
integration-share-invitation = Share invitation
integration-stopping-suffix = { " · Stopping" }
integration-retry-invitation = Retry original delivery invitation
integration-same-loom = Same Loom
integration-offline-unavailable = Offline unavailable
integration-automatic = Automatic
integration-receive = Receive
integration-delivery-targets = Delivery targets
integration-offline-directory-partial = { " · Offline directory incomplete" }
integration-offline-directory-busy = { " · Offline directory busy" }
integration-offline-directory-unavailable = { " · Offline directory unavailable" }
integration-saved = Saved
integration-unresolved = Unresolved
integration-retry-presentation-receipt = Retry presentation receipt
integration-retry-presentation = Retry presentation
integration-detach-delivery = Detach delivery binding
integration-saving-receive-policy = Saving receive policy…
integration-pause = Pause
integration-reject = Reject
integration-refresh-inbox = Refresh delivery inbox
integration-offline-prefix = { "Offline · " }
integration-restore-accepted = Restore accepted delivery
integration-reject-delivery = Reject delivery
integration-enable-source-edits = Enable / resume source collaborative annotations
integration-submit-edits = Submit / retry collaborative changes
integration-one-way = One-way data
integration-two-way = Two-way data
integration-keep-local-edits = Keep local collaborative changes
integration-use-remote-edits = Use remote collaborative annotations
integration-cancel-edit-submit = Cancel current collaborative submission
integration-restore-readonly = Restore the accepted delivery read-only
integration-accept-this-delivery = Accept this delivery
integration-accept-delivery = Accept delivery
integration-join-viewer = Join remote viewing…
integration-stopping = Stopping
integration-viewing = Viewing
integration-joining = Joining
integration-refresh-remote-sessions = Refresh remote session directory
integration-open-art-preview = Open Art (native preview)…
integration-confirm-surface-actions = Review pending Surface actions…
integration-resume-surface-batch = Continue remaining Surface batch actions
integration-no-loom = Loom: no service selected
integration-choose-loom = Choose Loom service…
integration-submit-pairing = Submit device pairing
integration-wait-admin = Wait for administrator approval
integration-get-renew-session = Obtain / renew authorized session
integration-cancel-clear-session = Cancel request and clear local session
integration-read-recovery = Read Surface recovery records…
integration-remount-candidate = Remount recovery candidate…
integration-query-recovery = Query recovery
integration-query-closed-surface = Query closed Surface
integration-unknown-art = Unknown Art
integration-recover-surface = Recover Surface
integration-read-recovery-title = Read Surface recovery records
integration-configure-trigger = Configure trigger
integration-trigger-pending = Configure trigger (submitting)
integration-trigger-confirmed = Configure trigger (confirmed)
integration-trigger-rejected = Configure trigger (rejected; retry available)
integration-trigger-unknown = Configure trigger (result unknown; rejoin)
integration-add-trigger = Add trigger
integration-view-observations = View observations and trigger records
integration-view-observations-failed = View observations and trigger records (failed to open; retry)
integration-configure-art-trigger = Enable or edit automatic Art trigger…
integration-stop-art-trigger = Stop automatic Art trigger
integration-acquire-remote-control = Acquire remote control
integration-release-remote-control = Release remote control
integration-remote-reconnecting = Otter Remote Viewer · Reconnecting
integration-remote-controlling = Otter Remote Viewer · Controlling
integration-remote-acquiring = Otter Remote Viewer · Acquiring control
integration-remote-control-failed = Otter Remote Viewer · Control failed
integration-remote-viewer = Otter Remote Viewer
integration-observations-title = Otter · Observations and trigger records
integration-truncated = …[truncated]
integration-unknown = Unknown
integration-detected = Detected
integration-observing = Observing
integration-stable = Stable
integration-triggered = Triggered
integration-stale = Stale
integration-error = Error
integration-application-adapter = Application adapter
integration-vision = Vision
integration-exact = Exact
integration-unsupported = Unsupported
integration-observations-heading = [Observations]
integration-trigger-registry-heading = [Trigger registrations · Latest confirmed snapshot]
integration-enabled = Enabled
integration-disabled = Disabled
integration-dispatching = Dispatching
integration-skipped = Skipped
integration-failed = Failed
integration-live-control-unavailable = Otter Live · Control unavailable
integration-live-hook-missing = The Live control DLL is missing. Extract the entire Otter package to a new folder and restart Otter.
integration-live-hook-unreadable = The Live control DLL could not be loaded. Extract the entire Otter package to a new folder and restart Otter.
integration-live-hook-mismatch = The Live control DLL does not match this build. Extract the entire Otter package to a new folder and restart Otter.
integration-live-controlling = Otter Live · Controlling
integration-live-enabling = Otter Live · Enabling
integration-stop-source-control = Stop controlling source window
integration-source-control-pending = Control source window (enabling)
integration-source-control-failed = Control source window (last attempt failed; retry)
integration-control-source = Control source window
integration-live-source-closed = Live source is closed
integration-window-region-no-observation = Window regions do not share whole-window observations
integration-source-not-window = This source is not a window
integration-live-no-frame = Live has no publishable frame yet
integration-source-control-busy = Source does not support remote control, or control is already active or being released
integration-project-live = Project Live to a device…
integration-publish-live = Publish Live to Loom
integration-publish-live-control = Publish Live and allow remote control
integration-stop-live-publication = Stop Live publication
integration-publish-live-observation = Publish Live and share window observations
integration-live-publishing = Publishing Live…
integration-live-published = Live published
integration-live-reconnecting = Live reconnecting…
integration-live-publication-stopping = Stopping Live publication…
integration-publication-failed = Publication failed (retry available)
integration-publication-unconfirmed = Publication stopped; server closure unconfirmed
integration-disconnect-live = Disconnect Live link…
integration-create-live-link = Create link from Live…
integration-refresh-live-links = Refresh link snapshot and notify downstream
integration-stop-live-keep-frame = Stop Live and keep current frame
integration-close-live-recycle = Close Live and move to recycle bin
integration-discard-live = Discard Live (do not keep frame)
integration-groups = Groups
integration-create-group = Create group…
integration-remove-from-group = Remove from current group
integration-rename-group = Rename current group…
integration-add-art = Add Art…	Shift+1
integration-no-capabilities = No node capabilities available
integration-choose-capability = Choose node capability
integration-parameter-init-failed = Capability parameter initialization failed
integration-invalid-parameters = Parameters are invalid, include private fields, or exceed capacity limits
integration-advanced-parameters = Advanced parameters (JSON)…
integration-enable-parameter = Enable parameter
integration-disable-parameter = Disable parameter
integration-clear-image = Clear image
integration-restore-default = Restore default
integration-edit-parameters = Edit parameters
integration-loading-capabilities = Loading node capabilities…
integration-capabilities-load-failed = Node capabilities failed to load
integration-capabilities-not-loaded = Node capabilities have not loaded
integration-load-capabilities = Load node capabilities
integration-art-queued = Art service queued
integration-art-running = Art service running
integration-art-complete = Art service completed
integration-art-failed = Art service failed
integration-art-cancelled = Art service cancelled
integration-art-ready = Art ready
integration-art-output-notification-failed = Could not prepare Art output notification
integration-art-output-uncommitted = Art output was not committed: target node or result identity changed
integration-art-target-closed = Art target is closed
integration-art-host-type-changed = Art host type changed
integration-art-host-identity-changed = Art host identity changed
integration-art-port-proof-missing = Art service lacks a signed proof for saved ports
integration-art-visibility-proof-missing = Art service lacks a signed proof for saved visibility
integration-art-port-proof-invalid = Art port proof is invalid
integration-art-input-conflict = Legacy default Art input conflicts with custom input; original link retained
integration-art-input-link-invalid = Custom Art input link is invalid
integration-art-host-closed-locked = Art host is closed or locked
integration-art-busy = Art is running or being released; try again later
integration-art-state-retain-failed = Could not retain Art state
integration-art-workspace-id-failed = Could not create Art workspace identity
integration-art-instance-id-failed = Could not create Art instance identity
integration-art-start-rejected = Art did not start: check device authorization, issuer trust, and configuration
integration-art-view-stopped = Art view stopped
integration-art-stopped = Art stopped
integration-art-prepare-failed = Art description or preparation failed
integration-art-host-preparation-stale = Art host changed; stale preparation discarded
integration-art-image-preparation-stale = Art image source changed; stale preparation discarded
integration-art-view-create-failed = Could not create local Art view
integration-art-host-create-failed = Could not create Art host or start execution thread
integration-art-image-not-ready = Art image input is not ready
integration-art-image-budget = Art image preparation exceeds its budget or is being released
integration-art-image-prepare-failed = Art image input preparation failed
integration-art-image-cancelled = Art image preparation was cancelled
integration-art-image-proof-failed = Could not retain Art image credentials
integration-art-image-not-local-png = Art image input is not a prepared local PNG
integration-art-image-channel-budget = Art image resources exceed the local channel budget
integration-art-input-graph-invalid = Art input graph is invalid
integration-art-input-id-failed = Could not retain Art input identity
integration-art-input-link-failed = Could not retain Art input link
integration-art-confirm-title = Otter · Art service confirmation
integration-allow-once = Allow once
integration-watch-live-projection = Watch Live projection…
integration-surface-not-open = Surface did not open: { $reason }
integration-surface-action-incomplete = Surface action did not complete: { $error }
integration-surface-image-incomplete = Surface image did not complete: { $error }
integration-surface-open-count =
    { $count ->
        [one] Opened { $count } Surface window
       *[other] Opened { $count } Surface windows
    }
integration-lifecycle-incomplete = Lifecycle action did not complete: { $error }
integration-surface-scene-rejected = Surface scene was rejected: { $error }
integration-image-install-failed = Could not install image: { $error }
integration-image-request-invalid = Invalid image request: { $error }
integration-javascript-settlement-failed = JavaScript settlement failed: { $error }
integration-javascript-ended = JavaScript execution ended: { $error }
integration-javascript-frame-rejected = JavaScript frame was rejected: { $error }
integration-attachment-stop-not-started = Attachment stop did not start: { $error }
integration-attachment-stop-incomplete = Attachment stop did not complete: { $error }
integration-host-capability-invalid = Invalid host capability: { $error }
integration-window-observation-unavailable = Window observation is unavailable: { $error }
integration-publication-source-invalid = Invalid publication source: { $error }
integration-live-subscription-failed = Live subscription failed: { $error }
integration-review-action = Review: { $action }
integration-cancel-action = Cancel: { $action }
integration-art-progress = Art service running { $percent }%
integration-capability-count = { $count } capabilities
integration-linked-parameter = { $label }: { $preview } (linked)
integration-choose-parameter-file = { $label }: Choose file…
integration-clear-parameter-color = { $label }: Clear color
integration-edit-trigger = Edit trigger: { $id }
integration-disable-trigger = Disable trigger: { $id }
integration-stop-delivery =
    { $stopping ->
        [yes] Stop delivery: { $name } · Stopping
       *[no] Stop delivery: { $name }
    }
integration-offline-peer = Offline trust · { $name }
integration-send-group = Send group: { $name } · { $count } targets · { $unavailable } unavailable
integration-stop-group = Stop group: { $name }
integration-target-count = Delivery targets: { $count }{ $suffix }
integration-detach-delivery-label =
    { $saved ->
        [yes] Detach saved delivery binding: { $id }
       *[no] Detach pending delivery binding: { $id }
    }
integration-detach-delivery-confirm =
    Detach this delivery's remote binding? This cannot be undone. Local images will be retained.
    Service: { $origin }
    Delivery: { $id }
integration-accept-delivery-label =
    { $offline ->
        [yes] Accept offline delivery: { $name }{ $suffix } · { $id }
       *[no] Accept delivery: { $name }{ $suffix } · { $id }
    }
integration-accept-delivery-confirm =
    { $accepted ->
        [yes] Restore the accepted delivery read-only and save it to the current workspace?
       *[no] Accept this delivery and save it to the current workspace?
    }
    Source: { $source }
    Service: { $origin }
    Delivery: { $id }
integration-authorization-action-failed = Authorization action failed: { $error }
integration-remount-confirm =
    Remount this candidate?
    Service: { $origin }
    Art: { $art }
    Node: { $node }
    Attachment: { $attachment }

    This contacts the server and does not recreate the Art.
integration-tile-identification =
    Otter · Physical display output

    { $name }
    { $width } × { $height } pixels

    Device: { $device }
    Output: { $output }

    Closes in { $seconds } seconds
integration-stop-viewing = Stop viewing: { $name } · { $status }
integration-display-limit = …Display limit reached
integration-await-observation = Waiting for an authorized observation snapshot
integration-observation-summary = Observations: { $summary } · { $count } items · { $registrations } trigger registrations
integration-observation-timing = { "  " }Sampled at { $sample } ms · Stable since { $stable }
integration-observation-value = { "  " }Value: { $value }
integration-observation-reason = { "  " }Reason: { $reason }
integration-observation-condition = { "  " }{ $operator } { $operand } · Stable for { $stable } ms · Minimum confidence { $confidence }
integration-observation-target = { "  " }Target: { $instance } / { $attachment } / { $node } / { $event } / { $action }
integration-observation-audits = [Trigger history · Latest { $recent } / { $count } items]
integration-observation-request = { "  " }Request: { $request }
