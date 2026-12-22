const RESERVED_DEVICES: &[&str] = &[
    "CONIN$", "CONOUT$", "COM0", "LPT0", "COM¹", "COM²", "COM³", "LPT¹", "LPT²", "LPT³", "CON",
    "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const PROTECTED_ROOTS: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "system volume information",
];

/// Validate that `raw` is a clean local drive-absolute Windows path without traversal,
/// UNC/device prefixes, reserved DOS device names, or protected OS directories.
pub fn validate_local_abs_path(raw: &str) -> Result<(), &'static str> {
    if raw.is_empty() || raw.len() > 1024 {
        return Err("cli_invalid_path_length");
    }
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("cli_path_control_char");
    }
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return Err("cli_path_unc_or_device_rejected");
    }
    let bytes = raw.as_bytes();
    let is_drive_abs = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    if !is_drive_abs {
        return Err("cli_path_must_be_local_absolute");
    }
    let rest = &raw[3..];
    let mut parts = Vec::new();
    for seg in rest.split(['\\', '/']) {
        if seg.is_empty()
            || seg.ends_with(['.', ' '])
            || seg.contains(['<', '>', '"', '|', '?', '*'])
            || seg.chars().any(char::is_control)
        {
            return Err("cli_invalid_path_component");
        }
        if seg == "." || seg == ".." {
            return Err("cli_path_traversal_rejected");
        }
        if seg.contains(':') {
            return Err("cli_path_ads_rejected");
        }
        let stem = seg.split('.').next().unwrap_or(seg).trim_end();
        if RESERVED_DEVICES
            .iter()
            .any(|dev| stem.eq_ignore_ascii_case(dev))
        {
            return Err("cli_path_reserved_device");
        }
        parts.push(seg.to_ascii_lowercase());
    }
    if let Some(first) = parts.first() {
        if first.contains('~') || PROTECTED_ROOTS.iter().any(|p| first == p) {
            return Err("cli_path_protected_system_dir");
        }
        if first == "programdata"
            && parts
                .get(1)
                .is_some_and(|second| second == "microsoft" || second.contains('~'))
        {
            return Err("cli_path_protected_system_dir");
        }
    }
    Ok(())
}
