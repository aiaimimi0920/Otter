# OCR extension: QR codes and barcodes

Static pins index text and codes locally when idle; silent OCR and CLI file OCR share the same offline scan. A code-only image can supply copyable text even without an OCR language pack. No permanent code card is drawn. Right-click a recognized code to copy its content; only a validated HTTP(S) link offers an explicit Open action. Recognition itself never launches anything. `Ctrl+4` copies the combined text, requesting an immediate scan on a cache miss.

The default build scans QR, Data Matrix and PDF417 with the locked `rxing` readers and Code 128, EAN-13, EAN-8 and UPC-A with bounded local scan lines. Decoding uses a grayscale working image with a maximum edge of 1600 px. Very small, rotated or damaged symbols may not be recognized. This is separate from [projection invitation QR codes](QR_PROJECTION.md).

Structured `codes` retain the decoded text, including surrounding spaces. A large QR preview and its matching thumbnail have separate right-click targets, while overlapping detections of the same symbol are merged. A QR code and a Code 128 barcode with the same value also produce two records but only one copy line. Text cards and merged `fullText` show unsafe control and bidirectional override characters as visible escapes such as `\u001b`. Read `codes[].text` from parsed CLI JSON when exact values are needed; treat them as untrusted input.

### Authorized Loom OCR

Loom owns capability packages, installation, authorization and decoded results. Otter dispatches commands
for the selected pin, mounts attachments and presents authorized Surfaces.
Supported symbologies, results and actions come from the currently enabled capability package,
not a built-in Otter decoding contract.

- Loom OCR is separate from default local pin indexing. Its commands require a matching enabled catalog entry and authorization.
  The host recognizes visibility for `neuro.official/ocr.codes.v1` and text OCR attachments.
  Actual coverage depends on the capability response; shortcuts neither install capabilities nor bypass authorization.
- Recognized content is data: it does not automatically open links or execute programs. Link commands
  and similar actions must use authorized host operations. Recognition, a trusted capability manifest,
  or a URL alone does not grant permission for external execution.
- Local capture and editing remain available without a matching capability.
  Importing a projection invitation is not a general-purpose code scanner.

For Otter changes, inspect [`extension_command_route.rs`](../../native/src/desktop/extension_command_route.rs)
and [`extension_visual.rs`](../../native/otter-media/src/extension_visual.rs), and run
`cargo test --locked --manifest-path native/Cargo.toml -p otter-media --lib extension_visual`.
Loom owns capability-package symbology and decoding regressions; Otter host tests do not replace them.

### Local structured OCR reader (Otter contract, not a provider capability claim)

On a settled static pin, **Structured OCR · Preview and export** reads already mounted,
visible attachments from `neuro.official/ocr` with schema version `"1"` and an active
matching data-type declaration. It does not request recognition or send an image.
Unlike a renderer contribution, neither reserved type can supply a scene, a command
or a clipboard action. Live pins and derived display frames are not eligible.

**Provider check:** At Loom `d76c71fb7ba47ca5f53155550a26e864933282f3`
(workspace `0.2.2`, official OCR package `1.3.1`), the package declares
`ocr.result.v1` and `ocr.codes.v1`, not the table or formula types below.
See Loom `capability-packages/ocr/capability.manifest.json` (`dataTypes`),
`apps/ocr-host/src/commands.rs` (`RESULT_TYPE_ID`, `CODES_TYPE_ID`), and
`docs/OCR_CONTRACT.md` (geometry and text spans). Text block bounds and
recognition-aligned character/word spans are not cell outlines or merged-cell
spans. Do not subdivide a block or infer a table from these coordinates.
Before enabling an on-image grid, require a versioned provider declaration
**and emitted attachment** binding each cell's source-pixel geometry and
logical spans to the same source revision and dimensions. Verify with a
synthetic unequal-width, merged-cell table; reject stale revisions, overlapping
logical spans and out-of-image geometry. Until then selection is preview-only.

Each attachment describes **one** result. Its payload must carry `sourceRevision`,
`sourceWidth`, `sourceHeight` matching the current source and a positive, in-image
`bounds` object (`left`, `top`, `width`, `height`, in source pixels).

- `neuro.official/ocr.tables.v1`: positive integer `rows` and `columns`, with
  at most 10,000 coordinates. `cells` is an unordered array of zero-based `row`,
  `column`, `text` (string or explicit null) and optional positive `rowSpan`,
  `columnSpan`. An absent coordinate or null is blank; overlapping spans,
  missing text fields and out-of-range indices reject the whole result. A merged
  cell exports its text once, at the top-left. Per-field limit: 4 KiB UTF-8;
  aggregate cell text: 256 KiB.
- `neuro.official/ocr.formulas.v1`: nonempty `latex` text and a Boolean `display`.
  Otter shows/exports literal `$…$` or `$$…$$` text; no TeX engine runs.

The protected preview cycles through at most 32 results. Tables show logical
pages of up to six rows by six columns. Drag within a page to select a rectangle;
the status shows one-based row and column ranges. Click a numbered column header,
or tab to it and press Space, to select that entire logical column across all rows.
These controls are column indices, not recognized headings. Selecting does not copy
or export. Normally changing page selects that page. To span pages, click one cell,
activate **Extend across pages**, navigate by rows or columns and click the opposite
corner. The range includes both endpoints, in either direction. Export stays disabled
until the second gesture finishes. **Whole table** resets the selection; switching
results forgets the anchor. An interrupted drag cannot export.
File buttons publish the selected range to a separately chosen local directory.
No filename is derived from the payload and existing files are not overwritten.
Only the formula preview's **Copy LaTeX** button requests clipboard publication.
Opening or hovering over a result never copies it.
CSV quotes every field; TSV/text use visible escapes for embedded tabs and line
breaks. Spreadsheet-sensitive prefixes are apostrophe-guarded; Markdown escapes
cell markup. Protected preview and file selection recheck source/catalog freshness.
Block bounds bind the result to its source but do not locate individual cells:
the contract supplies neither per-cell pixel bounds nor row/column edges.
The preview grid is not an image-aligned overlay. No live Loom package
interoperability is implied.
