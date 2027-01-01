//! Normalize extended-length Windows verbatim (`\\?\`) paths for user-facing display.
use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::Path,
};

pub fn shell_display_path(path: &Path) -> Cow<'_, OsStr> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    const VERBATIM: [u16; 4] = [92, 92, 63, 92];
    const UNC: [u16; 4] = [85, 78, 67, 92];
    if wide.starts_with(&VERBATIM) {
        let start = if wide[4..].starts_with(&UNC) {
            wide[6..8].copy_from_slice(&[92, 92]);
            6
        } else {
            4
        };
        return Cow::Owned(OsString::from_wide(&wide[start..]));
    }
    Cow::Borrowed(path.as_os_str())
}
