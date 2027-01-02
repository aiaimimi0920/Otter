# Otter dependency security

`native/Cargo.lock` is the active dependency inventory. The pinned OSV scanner checks that lock.
Dependabot and CodeQL are independent signals and do not substitute for reviewed exact-lock evidence.

CodeQL's bounded inventory distinguishes scan findings from inventory failures. An
`input_limit_exceeded` error includes the fixed budget name, observed count and maximum;
CI copies failure reports to the job summary and preserves the failing exit code.
Do not raise a budget or suppress findings without inspecting those measurements.
Reports omit source text, diagnostic messages and credentials.
The single-file budget is 32 MiB: Rust run `45737565530` produced 22,246,573 bytes,
exceeding the former 20 MiB cap after successful analysis. The 100 MiB aggregate
budget and all finding-count limits remain unchanged. Regression tests cover the
observed file size, the exact 32 MiB boundary and rejection of one extra byte.

```powershell
npm run test:dependency-security
npm run audit:dependencies
```

The local audit defaults to `Enforce` and writes validated JSON evidence; it does not generate SARIF.
The standalone dependency-security CI workflow defaults to `Advisory`, while its reusable `workflow_call`
defaults to `Enforce`. CI validates JSON and SARIF coverage, retains both reports and attempts SARIF upload before
evaluating the findings verdict. Scanner, coverage, report or upload failures remain failures in either mode.

`Advisory` reports findings without suppressing IDs. `Enforce` rejects blocking findings not covered by a
compliant exception; it is not a blanket rejection of every advisory record. Neither this policy nor a passing
policy-contract test establishes that the current dependency graph has no vulnerabilities.

Before changing a dependency, review source, license, feature set, advisories and lockfile changes.
`neuro-mini-ui` comes only from the approved NeuroDesign repository at a full Git SHA; the candidate checks
its resolved checkout, commit, files and MIT license. Renderer patches have separately verified manifests in
[`third_party`](../../third_party/README.md). The package gate inventories all-platform normal/build dependency materials,
including exact reviewed license supplements for QuickJS. When workspace test features
activate an optional dependency also used as a dev dependency, the collector checks
the locked offline `cargo tree --target all -e normal,build` for the two product roots.
It excludes only absent optional edges and requires the inventory to cover every
production name/version in that tree. There are no legacy frontend/runtime npm dependencies.

The offline matrix readers use upstream `rxing` 0.9.4 at commit
`912b1083ffd164b29e6b244e4845de9df06b107a`. Candidate source and license checks require exactly
`decoders`, `qrcode`, `encoding_rs`, `multi_barcode_readers`, `datamatrix` and `pdf417`.
The latter three add no dependencies at this revision. Linear decoding stays in Otter;
`oned` would add a procedural macro outside the lockfile.
This commit makes `chrono` optional and removes it from the native reader dependency graph;
the published 0.9.4 crate still depends on the unmaintained library (`RUSTSEC-2026-0543`).
Keep the full commit pin until a reviewed registry release contains this fix, and keep the
candidate source/license checks aligned with the resolved Git checkout. Do not enable
`client_support` or `wasm_support` without reviewing their additional dependencies.
Workspace crates that depend directly on `url` pin 2.5.9, which fixes `RUSTSEC-2026-0592`.

For any future exception, use a specific advisory, reason and bounded expiry in `security/osv-scanner.toml`;
the contract rejects broad package overrides, expired exceptions and expiry beyond the policy's maximum lifetime.
See [runtime security](SECURITY_BOUNDARIES.md)
and [provenance](../release/release-provenance.md). A package build or this policy test is not a vulnerability scan result.
