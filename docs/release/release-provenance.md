# Otter release provenance

Dispatch **Package Otter Windows candidate** on `main` for an **unsigned internal Windows x64 ZIP**.
See the [build and verification guide](../development/WINDOWS_NATIVE_BUILD.md).
These GitHub Actions artifacts are development candidates, not GitHub Releases or installers.
The separate **Build public Otter portable ZIP** workflow builds an unsigned portable release from a tag.
See the [signing policy](CODE_SIGNING_POLICY.md) for the separate requirements on a future signed installer.
Do not label an internal ZIP as a signed installer or UIAccess package.

A normal `main` push runs the selected product gates, including Release EXE/DLL startup, but does not
create or upload an internal ZIP. A candidate dispatch requires a successful product attempt on the exact
SHA before package creation. Documentation-only checks neither build an EXE nor authorize packaging.

The separate `Compile Windows (no package)` workflow uploads only a compilation receipt,
not binaries or a package. Its `compilationOnly=true`, `packageVerified=false` and
`formalReleaseApproved=false` fields distinguish compiled EXE/DLL hashes from candidate
provenance. Success does not satisfy or bypass `build-windows-exe` tests or startup,
the manual candidate's package gates, or formal release requirements.

- `build-native-candidate.ps1` binds the Git revision/dirty state, input hashes, exact Cargo resolution,
  pinned NeuroDesign input, tool versions and the EXE/DLL digests. It rejects changes to the inventoried build inputs,
  tool snapshot or `HEAD` during the build; this is not a claim to track every file in the worktree.
- Packaging rechecks the input snapshot and collects applicable third-party license materials.
  `package-manifest.json` records SHA-256 digests for its listed payload files, excluding the manifest itself.
  These hashes are byte-consistency evidence, not a cryptographic publisher signature. The independent archive
  verifier validates file layout and digests.
- The packaged startup probe uses the actual extracted EXE and an isolated profile; it does not replace physical or joint acceptance.
- Dirty source may be used only as internal evidence. Public publication requires an exact clean source, a passed
  dependency review, the required runtime gates and separate maintainer approval.

## Public Windows x64 portable release

1. With maintainer approval, align the product versions and set `internalRevision` to zero.
   Push the reviewed commit to `main`. Require a successful `Build Otter EXE` on that SHA,
   not a documentation-only or compilation-only check (`slim` product gates on ordinary public releases,
   or `full` for unknown/shared inputs, and `full` native + doctest gates on every 5th public
   `vx.y.z` milestone release). Manually dispatch **Dependency Security** on
   `main` and require a passing enforce-mode scan on the exact commit before tagging.
   An internal Windows candidate ZIP is optional and is not a public release prerequisite.
2. Create a new lowercase three-part tag at that commit, strictly greater than all existing official
   `vx.y.z` tags. CI counts these tags in numeric version order, not creation-date order.
   Never backfill an older missing version or move, rename or delete a counted tag; this keeps
   a previous release's ordinal and required milestone gates stable. Dispatch `public-portable.yml` **on the tag**.
   The workflow checks a successful official product attempt for the exact commit
   and required test tier, enforces the OSV verdict on the exact lock, then builds the
   EXE and DLL afresh from a clean tag reachable from `origin/main`, without restoring a compiled
   target. Only internal CI uses the cleaned, reusable ThinLTO target. There is no internal ZIP input.
3. The workflow independently validates the archive, starts its extracted EXE, and attests its SHA-256
   using GitHub build provenance. The static manifest grants no publication approval; the runtime receipt and
   successful workflow are separate evidence. Windows binaries are unsigned and do not request UIAccess.
4. From the successful run, verify the ZIP and `.sha256` against both receipts and the artifact attestation.
   Check `build-provenance.json` for the repository, tag, SHA, run and attempt. Upload only the verified ZIP
   and checksum to a **new draft** at that existing tag; check both uploaded digests before publishing.
   Read back the public release, tag and downloads. Do not overwrite existing tags or assets.

To exercise the public pipeline without issuing a tag, dispatch **Build public Otter portable ZIP**
on `main` with `validation_only=true`, optionally setting `expected_sha`. This requires full
same-SHA product evidence, the verified manual candidate, and exact-lock OSV enforcement.
It rebuilds with the public Release profile and a fresh target, verifies an **internal** ZIP
and cross-checks the two receipts. It does not run official-tag identity validation or
generate an attestation, public ZIP, GitHub Release, or deploy anything.

## Versioning

- Public identity is `vx.y.z`; historical uppercase tags retain their original identity.
- Internal identity is `vx.y.z.n`. Run `npm run version:internal` once per internal development iteration and include
  `version-state.json`; do not create a public tag or bump the public version as part of that iteration.
  Documentation-only changes do not require an internal version increment.
- Keep the three-part public version aligned in `package.json`, `version-state.json`, `native/Cargo.toml`,
  and every manifest in `scripts/native-candidate/workspace-subcrates.json` (core, interaction, media, runtime,
  updater and hover hook). Candidate source and license inventories validate the same allowlist
  against locked metadata. Keep embedded updater scripts in the owning package.
  `npm run verify:version` checks those fields and the `otter-native` package entry in `native/Cargo.lock`;
  it does not check every workspace package entry in the lockfile.
- A separately authorized public release advances the three-part version and resets `internalRevision` to zero.
  The fourth component identifies an internal build in provenance, not a Cargo or npm dependency version.
  Internal candidates and four-part tags are not inputs to a public release.
