# OCR extension: QR codes and barcodes

Unlike [projection invitation QR codes](QR_PROJECTION.md), scanning codes on a pin uses an optional Loom OCR capability.
Loom owns capability packages, installation, authorization and decoded results. Otter dispatches commands
for the selected pin, mounts attachments and presents authorized Surfaces.
Supported symbologies, results and actions come from the currently enabled capability package,
not a built-in Otter decoding contract.

- When the catalog provides the binding and the selected image meets the enabled command's conditions
  and authorization requirements, `Ctrl+4` requests OCR; `Alt+4` toggles available OCR result layers.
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
the status shows one-based row and column ranges. Changing page selects that
page; **Whole table** resets the selection. An interrupted drag cannot export.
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
