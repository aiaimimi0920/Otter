## Native action feedback. Diagnostic details and user content are passed through unchanged.
action-new-window-failed = Cannot create a workspace window.
    { $error }
action-new-pin-failed = Cannot create a pin. The original document is unchanged.
    { $error }
action-hotkey-failed = Cannot change the Ctrl+1 capture shortcut. Another application may be using it.
    { $error }
action-hotkey-degraded = Global capture ({ $shortcuts } unavailable)
action-hotkey-menu = Global capture / Live / scrolling capture
action-hotkey-suspended = Capture shortcuts suspended in full screen
capture-loupe-keys = Tab: Format · Z · W: WCAG
capture-loupe-boolean-keys = Tab: Refine · ⇧Tab: Format
capture-loupe-wcag-keys = ⇧W: Replace · ⇧C: Copy
capture-wcag-normal = Text
capture-wcag-large = Large/UI
capture-wcag-fail = Fail ✕
pin-palette-open = Extract palette
pin-palette-close = Close color palette
pin-palette-copy-css = Copy CSS
pin-palette-pin-card = Pin card
pin-palette-card-title = Otter · Dominant colors
pin-palette-card-black = Black text
pin-palette-card-white = White text
review-mask-prev = Previous
review-mask-next = Next
review-mask-include = Mask this line
review-mask-key = Possible credential
review-mask-phone = Possible phone number
review-mask-email = Possible email address
review-mask-apply = Mask selected lines
review-mask-help = Check each line. Selected areas turn solid black in a single undoable edit. OCR can miss content. Check the entire image before sharing.
review-mask-required = Forced redaction is on. All candidates will be masked. Cancel to review manually instead. Check the entire image before sharing.
review-mask-unavailable = Cannot preview or apply this mask. Check the pin and try again.
review-mask-status = Detected line { $index } of { $total } · Selected: { $selected } · The original remains in local history.
review-mask-done = Masks applied. Nothing was shared. Check the pin before sharing again.
review-no-match = No matches in cached OCR lines. Sensitive information may still be visible. Check the image and use solid redaction as needed.
review-no-ocr = Not scanned: no OCR text available
capture-size-more = Z: More
capture-size-quick = Z: More  Q: Card
capture-size-quick-on = Z: More  Q: Card ✓
action-shortcut-settings = Configure shortcuts in Loom…
action-shortcut-settings-guide = Connect this Otter device to Loom. In Loom, open Settings → Otter → Shortcuts, choose this device, and apply the bindings. Otter keeps its last saved bindings when disconnected.
action-shortcut-import-conflict = Shortcut settings differ from this profile. Change shortcuts through Loom, not by importing a naming file.
action-privacy-import-conflict = The imported file uses a different forced redaction setting. Change this setting in Loom, not by importing a naming file.
action-open-failed = Cannot open the image. The original document is unchanged.
    { $error }
action-replace-one-image = Replacing an image requires exactly one image. The original document is unchanged.
action-replace-editable = Editable content cannot replace the current image.
action-replace-stale = The document changed while loading. Replacement was cancelled; open the image again.
action-import-failed = Cannot import images. The original document is unchanged.
    { $error }
action-drop-count = Drop between 1 and 32 images at a time.
action-drop-path = The dropped file path is empty or too long.
action-drop-incomplete = Cannot read the complete dropped file path.
action-image-loading = Images are still loading. Wait or press Esc to cancel.
action-open-paths-invalid = File selection is incomplete, contains an invalid path, or exceeds the batch limit.
action-flip-failed = Flip was not applied. The original image and annotations are unchanged.
    { $error }
action-rotate-failed = Rotation was not applied. The original image and annotations are unchanged.
    { $error }
action-erase-failed = Erase was not applied. The original document is unchanged.
    { $error }
action-crop-failed = Crop was not applied. The original frame and effects are unchanged.
    { $error }
action-resize-failed = Resize was not applied. The original annotations are unchanged.
    { $error }
action-rasterize-failed = Rasterization was not applied. The original annotations are unchanged.
    { $error }
action-blur-failed = Blur preparation failed. The original image and annotations are unchanged.
    { $error }
action-text-failed = Cannot start text input.
action-text-draft-rejected = Text was not saved. The draft exceeds the text limits or the available memory budget.
action-text-draft-unavailable = Cannot display this draft. Text is still in the editor.
    { $error }
action-font-failed = Cannot apply the font.
    { $error }
action-cache-failed = Cache settings were not changed.
    { $error }
action-copy-unavailable = Cannot schedule copying. The clipboard is unchanged.
pin-image-copy-confirmed = Pin image copied
pin-image-copy-published = This image has been written to the clipboard.
action-copy-failed = Copy did not complete.
    { $error }
action-paste-failed = Cannot paste the image. The original document is unchanged.
    { $error }
action-paste-no-image = The clipboard contains no usable image.
action-paste-one-file = Replacing an image requires exactly one clipboard file.
action-clipboard-files-invalid = The clipboard file list is invalid or exceeds the 32-file batch limit.
action-crop-selection = Crop selection
action-reset-crop = Reset crop
action-rasterize-selection = Rasterize selected annotations
action-rasterize-all = Rasterize all annotations
action-rasterizing = Rasterizing…
action-receive-upstream = Receive upstream images
action-inline-text = Enter annotation text
action-zoom-preview = Otter · Zoom preview
action-serial-radius = The sequence radius must be 8–999 image pixels. Settings were not changed.
action-session-unsaved = The workspace has not been saved safely. Complete the operation or exit Otter first.
action-configuration-changed = Node configuration changed; the previous preparation was cancelled.
action-hdr-unrestored = HDR (original file not restored)
action-capture-unrecorded = Not recorded
action-untitled-window = Untitled window
action-window-limit = Only the first 64 windows are shown
action-settings-recovery-title = Otter settings recovery
action-settings-recovery = The original settings file is missing; the only recovery copy was loaded.
    Original path: { $target }
    Recovery copy: { $recovery }
    No file was changed. Use Save As in naming settings; direct overwrite is disabled.
action-naming-import-failed = Naming settings were not imported.
    { $error }
action-naming-save-failed = File and cache settings were not saved.
    { $error }
action-naming-save-warning = File and cache settings were saved, but the old recovery file could not be removed: { $path }
    { $error }
action-naming-autosave-failed = Automatic saving stopped. Current settings are retained; resolve the error before enabling it again.
    { $error }
action-naming-load-first = Load a profile or save settings as a new file before enabling automatic saving.
action-naming-recovery-save = Recovered settings require Save As before automatic overwrite can be enabled.
action-naming-no-source = No settings file is loaded. Import one or start with --settings.
action-naming-recovery-update = Settings were loaded from a recovery copy. Use Save As; the recovery file will not be overwritten.
action-naming-new-file = Choose a new file. Save As does not overwrite existing files.
action-naming-import-title = Import settings (this session only; source file unchanged)
action-naming-save-title = Save file and cache settings as a new file
action-live-control-failed = Live source control is unavailable. Captured frames are retained.
    { $error }
action-live-stopped = Live stopped.
    { $error }
action-live-retain-failed = The Live frame was not retained.
    { $error }
action-live-start-failed = Cannot start Live.
    { $error }
capture-loupe-hex = HEX · 8-bit sRGB
capture-loupe-rgb = RGB · 8-bit sRGB
capture-loupe-hsl = HSL · sRGB
tray-delay = Delayed capture
tray-delay-three = Capture in 3 seconds
tray-delay-five = Capture in 5 seconds
tray-delay-cancel = Cancel delayed capture
capture-countdown-badge = Capture in { $seconds }s · { $size }
capture-countdown-freeze = Freeze in { $seconds }s
capture-last-unavailable = Last region unavailable. Select a new area.
capture-window-unavailable = No active window is available to capture.
capture-countdown-cancel = Cancel delayed capture

tool-auto-redact-sensitive = Auto-Mask Sensitive Text
review-auto-masked-count = Masked { $count } sensitive text regions. Select to adjust or press Ctrl+Z to undo.
review-ocr-offline = OCR unavailable. Check the Loom connection and OCR permissions.
pointer-title = Otter Pin Reference
pointer-handle = Handle
pointer-total = { $count } pins
pointer-single = Call `otter_get_visual_context` via Loom MCP with `{ $json }` to read the full pin image, annotation anchors and recognized text before answering:
pointer-many = Call `otter_get_visual_context` via Loom MCP for each handle using `{ $json }` to read the full images, annotation anchors and recognized text before answering:
pointer-failure = Reference not copied. Check the Loom connection and pin state.
pointer-not-copied = Could not copy the reference to the clipboard.
pointer-copied = Reference prompt copied. Handles expire in 15 minutes.
pin-art-all = All Arts…
pin-art-node-menu = Art Node
pin-context-copy = Copy image	Ctrl+C
pin-context-save = Export & beautify…	Ctrl+S
pin-save-plain = Quick save
pin-export-done = Saved · { $size }
pin-export-pages = Pages saved · { $size }
pin-export-reveal = Show last save in folder
pin-export-missing = Cannot locate the saved file
pin-flow-snapshot = One-Time Snapshot
tray-more = More Captures
tray-history = History
tray-recent = Recycle Bin
tray-favorites = Favorites
delay-freeze = Freeze
delay-region = Region
delay-start = Start
delay-select = Select
tray-find = Search…
tray-selected = { $count } selected
tray-files = Copy files
tray-delete = Delete selected
tray-paste = Pin to desktop
tray-restore = Restore selected
archive-menu = Automatic image archive
archive-copy = Archive copied images
archive-pin = Archive new pins
archive-directory = Choose archive folder…
archive-select-directory = Choose an existing local archive folder first.
archive-config-failed = Archive settings were not changed: { $error }
archive-consent = During this run, Otter will save PNG images in { $directory } without overwriting files. These are permanent files, not clipboard cache. Enable?
archive-queue-full = The image archive queue is full.
archive-failed = Image archive failed: { $error }. The original operation is unaffected.
paste-card-invalid = Clipboard text must contain valid text, at most 65,536 UTF-16 units and 400 lines.
paste-card-budget = This text card exceeds the available layout or image budget.
edit-rect-mask = Rectangular mask
edit-solid-mask = Solid redaction
edit-solid-color = Mask color
edit-text-wrap = Wrap text in a box
edit-box-width = Box width
edit-box-padding = Box padding
export-webp-lossless = WebP (lossless)
tray-token-elevated = Current session: running as administrator
tray-token-standard = Current session: not elevated
tray-token-unknown = Current session: unable to read elevation status
loom-needs-standard-session = Exit Otter and open it normally to use Loom or device projection.
export-webp-lossy = WebP (lossy)
export-quality-webp = WebP quality: { $quality } · Alpha is preserved losslessly.
export-quality-lossless = Lossless · Original transparency is preserved.
export-quality-white = JPEG quality: { $quality } · Transparency is composited onto white.
export-size-pending = Preparing preview…
export-size-exact = Encoded size: { $bytes } bytes
export-size-failed = Preview unavailable: { $error }
export-extension-mismatch = File extension doesn't match the selected format.
tool-spotlight = Spotlight
tool-shape = Shape
tool-shape-rect = Rectangle
tool-shape-round = Rounded rectangle
tool-shape-ellipse = Ellipse
tool-spot-rect = Rectangular spotlight
tool-spot-round = Rounded spotlight
tool-spot-ellipse = Elliptical spotlight
tool-spot-density = Spotlight dimming
tool-spot-blur = Background blur
tool-magnifier = Detail magnifier
tool-lens-zoom = Magnification
pin-ai-auto-hint = Auto AI hint
pin-ai-on-pin-editor = Show AI editor on pin
pin-ai-batch-mode = Batch send
pin-ai-extra-expand = Extra expand
pin-ai-send-all = Send all
pin-ai-send-all-count = Send all ({ $count })
pin-ai-apply-all = Apply all
pin-ai-whole-pin = Whole pin
pin-ai-multi-controls = Multi ({ $count })
pin-ai-control-item = Item #{ $index }
pin-ai-layer-item = Layer #{ $index }
pin-ai-composer-placeholder = Describe the adjustment…
pin-ai-orb = Edit with AI
pin-ai-add-reference = Add reference
pin-ai-reference-insert = Insert reference ID
pin-ai-reference-remove = Remove reference
pin-ai-layer-minus = Decrease layer count
pin-ai-layer-plus = Increase layer count
pin-ai-empty-tasks = No tasks
pin-ai-status-queued = Queued
pin-ai-status-running = Processing…
pin-ai-status-expanded = Done
pin-ai-status-failed = Failed
pin-ai-approve-yes = Accept
pin-ai-approve-no = Reject
pin-ai-task-retry = Retry
pin-ai-task-reedit = Edit again
pin-ai-task-remove = Remove
pin-ai-task-cancel = Cancel
pin-ai-task-locate = Locate target
pin-ai-send = Send (Enter)
pin-ai-queue = Add to queue (Enter)
pin-ai-error-offline = Loom AI is offline
pin-ai-error-denied = Loom AI not authorized or configured
pin-ai-error-changed = Loom settings changed
pin-ai-error-invalid = Invalid task or result
pin-ai-error-limit = Image or memory limit reached
pin-ai-error-unknown = Status unknown. Check Loom first
pin-ai-error-stopped = Stopped waiting for batch
pin-ai-error-timeout = Loom AI timed out
pin-ai-error-failed = Loom AI processing failed
pin-ai-error-source = Pin changed or unavailable
pin-ai-error-apply = Could not apply result
pin-ai-error-busy = Another task is running
pin-ai-error-mask = Mask notice not shown yet
pin-ai-error-worker = Local image processing failed
pin-ai-ab-before = A Original
pin-ai-ab-after = B Preview ({ $approved }/{ $total })
pin-ai-flow-polish = Flow polish
pin-ai-flow-default = Preset flow
pin-ai-flow-none = Free edit
pin-ai-flow-split = Split layers
pin-ai-flow-fill = Extract and fill
pin-ai-flow-extract = Extract subject
pin-ai-flow-mask = Mask redraw
pin-ai-layer-count = { $count }L
pin-ai-add-pin = Add pin
pin-ai-add-layer = Add layer
pin-ai-add-image = Add image
pin-ai-mask-send = Send = checked
toast-open-folder = Open folder
toast-loom-settings = Loom settings
toast-ocr-translate-connect = Connect to Loom and enable text translation.
toast-ocr-translate-busy = Another task is running. Try again shortly.
toast-ocr-translate-selection = Select 1–16,384 characters to translate.
toast-ocr-translating = Translating selected text…
pin-ocr-scan-formulas = Identify formulas on pin
toast-formula-scan = Formulas found: { $count }
toast-formula-scan-failed = Could not recognize formulas. Original image kept.
toast-formula-word = Copied for Word · Formulas: { $count }
toast-formula-equation = Equation copied for Word
toast-formula-local-equation = Equation copied for Word · Local conversion
toast-formula-web-hint = Word web: Insert → Equation → paste in pane
toast-formula-latex = Copied as LaTeX · Formulas: { $count }
toast-formula-local-word = Copied for Word from selected text · No formula model used
toast-formula-local-latex = Copied as LaTeX from selected text · No formula model used
toast-ocr-edit-clipped = Not enough space to show all text. The full edit has been kept.
toast-formula-fallback = Formula recognition failed. Copied plain text instead.
toast-formula-changed = Image or clipboard changed. Nothing was overwritten.
export-use-original = Use original
export-output-original = Original
export-output-framed = Framed
action-live-layered-unavailable = Cannot capture this layered window
action-live-hide-denied = Could not hide the source window
action-live-size-changed = Source window resized
action-live-cross-monitor = Selection cannot span multiple displays
action-live-source-closed = Source closed or unavailable
long-capture-covered = Another window is covering the selection.
long-capture-one-window = Select an area inside a single scrollable window.
capture-delay-busy = Capture is still busy. Delayed capture was canceled.
