"""Stage trusted builds only. Never swap DLLs under target/ or an installed Otter."""

import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

MATRIX = "live_native_hooks::package_tests::cross_process_window_package_and_input_release"
RECOVERY = ("live_recovery_client::runtime_tests::"
            "actual_parent_exit_releases_surviving_menu_layer_without_hiding_or_moving_it")
LIBRARY_CASES = {
    "capture": (
        "capture_region::tests::hidden_native_region_selects_synthetic_pixels_and_cancels_without_document",
        "capture_region::release::element::tests::realtime_wheel_then_click_commits_the_displayed_level",
    ),
    "native": ("desktop::application::chrome::tests::window_tests::pin_lifecycle::pin_annotation_history_and_close_return_to_warm_owners",),
    "relay": ("live_relay_image::tests::loom_live_jpeg_v1_fixture_requires_negotiation_and_decodes_both_panels",),
}


def run(exe, case, name, *, ignored=True):
    result = subprocess.run(
        [str(exe), *(["--ignored"] if ignored else []), "--exact", name, "--nocapture", "--test-threads=1"],
        env={**os.environ, "OTTER_HOOK_CASE": case},
        cwd=exe.parent, timeout=60, check=True, stdout=subprocess.PIPE, text=True,
    )
    if "1 passed;" not in result.stdout or name not in result.stdout:
        raise RuntimeError(f"{case}: test not executed: {name}")
    print(f"{case}: {name} passed", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runtime_test", type=Path)
    parser.add_argument("current_dll", type=Path)
    parser.add_argument("old_dll", type=Path)
    parser.add_argument("--old-sha256", required=True, help="digest of a reviewed earlier build")
    for owner in LIBRARY_CASES:
        parser.add_argument(f"--{owner}-test", type=Path, help="provide all three library test binaries or none")
    args = parser.parse_args()
    libraries = {owner: getattr(args, f"{owner}_test") for owner in LIBRARY_CASES}
    if any(libraries.values()) and not all(libraries.values()):
        parser.error("--capture-test, --native-test and --relay-test must be supplied together")
    if hashlib.sha256(args.old_dll.read_bytes()).hexdigest() != args.old_sha256.lower():
        parser.error("old DLL digest mismatch")
    with tempfile.TemporaryDirectory(prefix="otter-live-package-") as temp:
        for case in ("missing", "damaged", "old", "matched"):
            root = Path(temp).resolve() / case
            root.mkdir()
            exe = root / "runtime-test.exe"
            shutil.copyfile(args.runtime_test, exe)
            dll = root / "otter_live_hover_hook.dll"
            if case == "damaged":
                dll.write_bytes(b"MZ truncated")
            elif case in ("old", "matched"):
                shutil.copyfile(args.old_dll if case == "old" else args.current_dll, dll)
            run(exe, case, MATRIX)
            if case == "matched":
                run(exe, case, RECOVERY)
            if args.native_test:
                # Stage alongside the same DLL, not next to Cargo's matching build.
                for owner, source in libraries.items():
                    staged = root / f"{owner}-test.exe"
                    shutil.copyfile(source, staged)
                    for name in LIBRARY_CASES[owner]:
                        run(staged, case, name, ignored=False)


if __name__ == "__main__":
    main()
