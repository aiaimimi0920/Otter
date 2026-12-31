# Otter Repository Instructions

Scope: this independent Otter repository and all of its subdirectories.

Otter owns the visual desktop, capture, overlay/canvas, editing, and local
integration surfaces. Preserve the repository boundary: integrate with Loom,
Talk, Tea, Gateway, and Platform through their contracts rather than copying
their internal implementations here.

Before development, read `CONTRIBUTING.md`, the README, and the owning design,
test, security, and release documents. When mounted inside Neuro,
`../docs/DEVELOPMENT_STANDARD.md` is the expanded common standard. This file is
self-contained so a standalone Otter checkout inherits the same mandatory rules.

Repository placement and contribution rules are maintained in
`docs/development/CODE_ORGANIZATION.md`. Read that document before adding or moving
files. Keep its ownership map and the architecture overview synchronized with
structural changes; do not duplicate business implementations in shared modules.

## Personal use comes first

Optimize Otter for individuals completing everyday tasks with as few interruptions
as possible. Apply these rules to new features and existing workflows you change:

- **One clear action is enough.** Remove redundant confirmation dialogs and do
  not add new ones. Applying, changing or removing a privacy mask or redaction
  should take effect immediately. Prefer undo or a preview. Keep a second prompt
  only when a mistake could cause serious, irreversible harm, such as permanently
  deleting the only copy of a project. Explain the specific loss in the prompt.
  Required authorization is not a second confirmation.
- **Recognition assists the workflow; it does not gate it.** If OCR, detection
  or another recognition step fails, times out or finds nothing, keep the user's
  selection and edits, skip only work that needs the missing result and continue
  the rest automatically. For example, if OCR cannot snap a mask to text, use
  the rectangle the user drew. If manual input is needed, offer it in place.
  Never require dismissal or a retry, report false success or silently drop a
  mask the user applied.

When verifying a changed workflow, check that one action works without a second
click and that a failed recognition step still leaves the next action usable.

## Mandatory incremental code-size standard

Effective code lines exclude blank lines, comment-only lines, and comment-only
multiline regions. A line containing code plus an inline comment still counts.
A repository language-aware checker, when present, is authoritative.

- Target about 150 effective lines; 100-250 is the preferred design range.
- 251-500 is acceptable only for one clear responsibility.
- For new or changed files at 501-700 lines, prose alone is not an exception:
  the checker requires a current exception. If the task sets a lower cap, that
  cap wins; a green `--mode strict` is not proof that every file is <= 500.
- A new file or new extraction result at 701-1500 is not complete; split it.
- More than 1500 is a hard violation with no waiver; split again.

The rule covers handwritten production code, tests, scripts, and styles.
Generated or immutable third-party files are excluded only by explicit policy.
Do not game the metric with comments, strings, minification, generated code,
renames, extensions, or dumping grounds named `common`, `utils`, or `helpers`.

## Legacy-debt ratchet

- Existing oversized files are grandfathered debt. Unrelated work does not have
  to split every historical file before it can finish.
- The grandfathering protects existing content, not future growth. New files,
  modules, responsibilities, types/functions, and material extensions are new
  code and must follow the limits.
- Put a new responsibility in a cohesive compliant module and leave only
  minimal wiring in an existing large file.
- A narrow correctness, security, compatibility, or wiring fix may be made in
  place without an unrelated rewrite. Avoid net growth where practical; report
  unavoidable growth and why immediate extraction would increase risk.
- A file that was at most 700 effective lines before the task must not cross
  700 because of the task.
- If the task explicitly refactors a large file, every new or fully migrated
  result must be at most 700 lines. Report unrelated debt honestly.

## Required development workflow

1. Measure affected files before design and check for stricter local policy.
2. Preserve behavior with focused tests; split by responsibility, dependency
   direction, state ownership, and resource lifetime rather than arbitrary size.
3. Add concise comments for module purpose and non-obvious invariants, trust
   boundaries, concurrency, cancellation, cleanup, and performance tradeoffs.
4. Review each new or materially changed file for input/auth/secret safety,
   injection and traversal, bounded memory/queues, task/handle/process cleanup,
   UI listener/window cleanup, blocking work, allocation/copying, and hot paths.
5. Run focused tests, directly dependent compile/typecheck/static checks, the
   official formatter, and any repository line checker.
6. Run `git diff --check` and inspect this independent repository's scoped diff.
7. For runtime or release work, run Otter's documented package/runtime gates;
   documentation-only governance changes do not require a fake release build.

Release and dependency changes must also follow `docs/release/release-provenance.md` and
`docs/security/DEPENDENCY_SECURITY.md`; a dirty candidate is evidence, not a publishable
formal release.

## How to write and change tests

- **Start with a behavior, not a test count.** For a bug, write a case that fails for
  the original reason and passes with the fix. Assert the observable contract: for
  example, “one click creates exactly one item numbered 1” requires checking both
  the count and the value. For a rejected operation, check what must remain unchanged.
- **Test at the lowest layer that can prove the contract.** Keep tests with the
  implementation, including Win32 or worker behavior owned by a library crate.
  Use the host for host behavior. Put product EXE/startup contracts under
  `native/tests/suites/` and register them
  through `native/tests/integration.rs`, not a new top-level test binary per scenario.
- **Use a table when only the data varies.** Give each row a meaningful case name
  and include it in assertion failures. Share immutable input or baseline renders,
  not mutable editor state. When merging tests, account for each old input, assertion
  and cleanup boundary. Keep separate `#[test]` entries when cases need different
  privileges, process isolation, failure handling or an independently runnable smoke test.
- **Give each case its own resources.** Scope a fixture so its HWNDs, COM guards and
  workers are released before the next case; shadowing `let fixture` does not drop the
  previous one. Read the foreground HWND at the start of each scenario that needs it.
  Prefer unique temporary directories and OS-assigned ports. If a case must touch
  shared desktop state (clipboard, foreground, cursor, global hotkeys), prefer
  an isolated desktop or disposable account. Release owned resources on success
  and failure; do not overwrite newer user state during cleanup. Verify the test
  is assigned to `win32-serial`: a process-local mutex cannot guard against other
  Nextest processes. Do not serialize a whole
  crate, add sleeps/retries, or ignore a failing assertion to make CI green.
- **Prove CI selects the test.** After adding, moving or renaming a host test, use
  the unscoped workspace inventory from the repository root:
  `cargo nextest list --locked --offline --workspace --manifest-path native/Cargo.toml --config-file native/.config/nextest.toml --profile ci`.
  For `slim`, append `-E` with the filter produced by `scripts/ci_test_tier.py`
  for the actual changed paths; for `full`, omit `-E` (do not pass an empty filter).
  Find the **exact test name** among the selected cases:
  a filename is not a Rust module path, and a nonempty list can contain only unrelated
  smoke tests. If a `slim` mapping misses it, fix the mapping and its Python regression;
  use `full` when the impact cannot be bounded. Preserve the `OtterTestUser` worker/token
  boundary and the original interactive desktop for tests that need real foreground.
- **List membership is not execution.** Run the affected cases with `cargo nextest run`
  and `--no-tests=fail`. Report what actually ran and any ignored or environment-blocked
  cases separately. Use `npm run test:full` for the default workspace suite plus doctests;
  a headless or synthetic pass is not evidence of real desktop or cross-machine behavior.

## Fast iteration and build-cache discipline

- Start routine functional hand-testing with `npm run dev:instant` (append
  `-- -PlanOnly` to see both outputs). The direct script still defaults to
  `local-fast` for optimized hand-tests. Neither replaces formal builds,
  package provenance, runtime/performance gates, or CI. See
  [native iteration](docs/development/NATIVE_ITERATION.md) for the fixed probes.
- One coordinator owns edits and builds per checkout. Check active work and WIP
  first. Independent writers need separate persistent C: worktrees and caches;
  never borrow another task's uncommitted inputs or target directory implicitly.
  Use the queued local commands below across trees. Coordinate raw Cargo, other
  projects and release builds separately; do not stop another writer or create a
  second cold cache to get around a wait. Overlap waits with read-only work.
- Batch related file reads, use existing test/build evidence, and verify at the
  lowest owning layer first. Stop when the stated acceptance criteria and required
  gates pass; do not repeat unchanged builds, tests, or broad searches without new
  evidence. For well-scoped work, prefer High reasoning where quality is maintained;
  reserve XHigh for complex design or diagnosis. Summarize completed changes and
  remaining risks at natural task boundaries rather than repeatedly compacting.

- Read related Rust modules and build/test scripts in parallel, plan 150-500
  effective-line module splits upfront, and implement each complete vertical
  slice in one coordinated batch so you do not pay a second split-and-relink pass.
- Preserve core -> media -> runtime -> host and core -> updater -> host.
  For the inner loop use `npm run test:focused -- -Domain <domain> -Filter 'test(...)'`.
  Choose the owning library (`core`, `media`, `runtime`, `updater`) before the host.
  Use `prefs-model` for wheel/placement/option policy, `ocr-scan` for OCR word
  boxes, `beautify` for frame composition and `surface-layout` for DirectWrite,
  text selection and intrinsic measurement. These are library slices with a
  default module selector; `-Filter` narrows it. They do not exercise the HWND,
  settings file or export pipeline. See `docs/development/NATIVE_ITERATION.md`.
  For the host start with `live`, `surface`, `save`, `capture`, `loom`, `canvas`,
  or the fixed combinations `export` and `ocr`. Keep the domain stable; batch
  selectors with `|`. Use `host` only when scope cannot cover the cases. A filter
  alone does not reduce the compiled suite. Check the actual selected names.
  Keep the normal CI inventory unscoped (`npm run test:inventory` for full),
  the single integration target, and all required execution gates above.
  Local workspace test commands prepare library harnesses before the normal
  host build. Do not start a second build while the first stage runs.
  When a full inventory is mandatory and the host feature gates themselves
  are unchanged, avoid a second host build: use `npm run test:inventory --
  -Cases 'binary exact::name,binary other::name'`. This verifies each exact
  row and runs the batch with the same workspace targets. Still exercise a
  changed scoped gate separately and prove the real CI selector for slim.
- Respect unified `CARGO_BUILD_JOBS=6` and `CARGO_INCREMENTAL=1` concurrency
  (`~/.cargo/config.toml` enables `lld-link`, `debug = 0`, `build-override`
  `opt-level = 3`, and heavy image/crypto crate `opt-level = 2`); use
  `npm run check:fast` (`+nightly -Z threads=6` isolated in `native/target-nightly-check`)
  for fast multi-core typechecks and `cargo nextest` (`native/.config/nextest.toml`)
  for process-isolated test execution with timeouts.
- Separate read-only review batches from code changes. Review independent directories
  in parallel, batch related fixes for focused verification, and overlap background
  Cargo builds with read-only pre-review. Read-only review does not require Cargo
  builds or `version:internal` bumps.
- Never run `cargo check --tests` immediately before an unchanged `cargo test`;
  format modified Rust files incrementally via
  `rustfmt --edition 2021 --config skip_children=true <files>`, reuse built test
  binaries under `native/target/debug/deps/` when Rust source is unchanged, and
  never spawn concurrent Cargo writers on `target/` or
  disposable cold `CARGO_TARGET_DIR` folders under `.tmp/`.

Any stricter repository-local checker or CI gate overrides this common floor.

## Public and internal versions

- Public releases use `vx.y.z`; internal iterations use `vx.y.z.n`.
- For an internal development iteration, check `version-state.json` and the
  pending diff before running `npm run version:internal`; do not bump twice for
  the same iteration. Include the change when a commit is requested. A version
  bump is not authorization to commit, push, tag or publish. Do not increment
  the public package or Cargo version for internal work.
- Advance the public three-part version only for an explicitly requested public
  release, align all package metadata, and reset `internalRevision` to zero.
- Cargo and npm retain three-part SemVer; the fourth part is a Otter build
  identity in provenance, not a dependency version. Never publish an internal
  candidate or a four-part tag through the public release pipeline.
- Follow `docs/release/release-provenance.md` for version commands and release gates.
