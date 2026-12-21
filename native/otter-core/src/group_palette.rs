//! Deterministic 6-color pin-group palette and collision-free default group naming.

/// Default Otter signal lime used for "All groups" notifications and ungrouped edge pills.
pub const DEFAULT_ACCENT_RGB: u32 = 0xD9FF38;

/// Neutral slate accent used for the built-in "Ungrouped" ("未分组") bucket in menus and flyouts.
pub const UNGROUPED_ACCENT_RGB: u32 = 0x94A3B8;

/// Six high-contrast accent colors tuned for Otter's `#090C11` dark obsidian surfaces.
pub const PALETTE: [u32; 6] = [
    0xD9FF38, // Neon Lime
    0x38BDF8, // Sky Cyan
    0xF472B6, // Rose Pink
    0xFB923C, // Warm Amber
    0xA78BFA, // Soft Violet
    0x34D399, // Mint Emerald
];

/// Return the RGB (`0xRRGGBB`) accent color assigned to a group slot index.
pub const fn color_for_index(index: usize) -> u32 {
    PALETTE[index % PALETTE.len()]
}

/// Convert `0xRRGGBB` to Win32 GDI `COLORREF` (`0x00BBGGRR`).
pub const fn rgb_to_bgr(rgb: u32) -> u32 {
    let r = (rgb >> 16) & 0xff;
    let g = (rgb >> 8) & 0xff;
    let b = rgb & 0xff;
    (b << 16) | (g << 8) | r
}

/// Convert `0xRRGGBB` into normalized `(r, g, b)` channels in `[0.0, 1.0]`.
pub fn rgb_channels(rgb: u32) -> (f32, f32, f32) {
    (
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
    )
}

/// Pick the smallest unused `"{prefix} {N}"` (`N >= 1`) so instant creation never duplicates names.
pub fn next_default_name<'a>(prefix: &str, existing: impl IntoIterator<Item = &'a str>) -> String {
    let taken: Vec<&str> = existing.into_iter().collect();
    for n in 1..=taken.len().saturating_add(2) {
        let candidate = format!("{prefix} {n}");
        if !taken.iter().any(|name| *name == candidate) {
            return candidate;
        }
    }
    format!("{prefix} {}", taken.len().saturating_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_cycles_cleanly_and_converts_color_channels() {
        assert_eq!(color_for_index(0), DEFAULT_ACCENT_RGB);
        assert_eq!(color_for_index(1), 0x38BDF8);
        assert_eq!(color_for_index(6), color_for_index(0));
        assert_eq!(rgb_to_bgr(0x123456), 0x563412);
        let (r, g, b) = rgb_channels(0xFF8000);
        assert!((r - 1.0).abs() < 1e-5);
        assert!((g - 128.0 / 255.0).abs() < 1e-5);
        assert!(b.abs() < 1e-5);
    }

    #[test]
    fn next_default_name_fills_gaps_without_duplicates() {
        assert_eq!(next_default_name("分组", std::iter::empty()), "分组 1");
        assert_eq!(next_default_name("分组", ["分组 1", "分组 2"]), "分组 3");
        assert_eq!(next_default_name("分组", ["分组 2", "设计参考"]), "分组 1");
        assert_eq!(
            next_default_name("Group", ["Group 1", "Group 3"]),
            "Group 2"
        );
    }
}
