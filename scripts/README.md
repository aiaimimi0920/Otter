# Otter scripts

Run from the repository root. See [build and package verification](../docs/development/WINDOWS_NATIVE_BUILD.md)
for the current PowerShell entry points (`build-native-local-fast.ps1` with `local-fast-cargo.toml` is for local hand-testing only, never formal candidate/release receipts). `native-candidate/` handles exact inputs, license materials and package checks.
For [local iteration](../docs/development/NATIVE_ITERATION.md), `test-native-focused.ps1` selects one domain,
including `surface-layout` for media-only DirectWrite and measurement tests.
`run-native-workspace.ps1` stages library harnesses before local workspace discovery or execution
(optional `-Cases` executes exact inventory rows on the same targets). `dev/BuildLane.ps1` coordinates the two with local
hand-test builds. `measure-native-iteration.py` measures one process tree without editing the checkout.
`tests/` holds reproducible package, [Live](../docs/features/LIVE_JOINT_TESTING.md) and
[projection](../docs/development/JOINT_TESTING.md#account-png-joint-testing) verification.
`tests/first-recognition.py`, `tests/live-hook-package.py` and `tests/joint-peer.py`
are opt-in [isolated acceptance tools](../docs/development/JOINT_TESTING.md#isolated-native-gates).
`tests/native-layered-session.py` checks [offline layered restore and checkpoint integrity](../docs/development/JOINT_TESTING.md#layered-pin-joint-testing) across real EXE launches.
Use only reviewed test builds and disposable identities, never a production signing key or profile.
`loom-connection/` handles [explicit import of public Loom connection details](../docs/features/LOOM_CONNECTION.md#importing-public-connection-details), not private credentials.
The package runtime and joint test runners reuse [`native-angle/build_job.py`](native-angle/build_job.py)
for Windows child-process cleanup. They do not use ANGLE to build the product.
For paired Release memory, CPU and EXE measurements, use the
[isolated runtime meter](../docs/development/WINDOWS_NATIVE_BUILD.md#measuring-release-footprint).
`intro-video/` holds the reproducible [workflow storyboard and Playwright/FFmpeg renderer](intro-video/README.md) for the README GIF and introduction MP4.
