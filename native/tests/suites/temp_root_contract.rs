//! Exercise the common temp-root fixture once, in the integration harness.
use crate::temp_root::{fixture_directory, local_c_temp_root, test_temp_root};
use std::fs;

#[test]
fn fixture_directory_only_accepts_children_and_preserves_ordinary_profile_paths() {
    let base = test_temp_root();
    let child = base.join(format!("otter-scratch-{:?}", unsafe {
        windows::Win32::System::Com::CoCreateGuid().unwrap()
    }));
    fs::create_dir(&child).unwrap();
    let checked = fixture_directory(&child.canonicalize().unwrap());
    assert_eq!(checked, child);
    assert!(std::panic::catch_unwind(|| fixture_directory(&base)).is_err());
    assert!(std::panic::catch_unwind(|| fixture_directory(base.parent().unwrap())).is_err());
    fs::remove_dir(checked).unwrap();
}

#[test]
fn local_c_temp_root_is_an_existing_directory() {
    assert!(local_c_temp_root().is_dir());
}
