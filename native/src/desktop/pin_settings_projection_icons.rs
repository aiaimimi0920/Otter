//! Static projection glyphs. The property control owns the ink, scale and disabled state.
pub(super) fn icon(name: &str) -> neuro_mini_ui::Icon {
    neuro_mini_ui::Icon::svg(source(name))
}

fn source(name: &str) -> &'static str {
    match name {
        "Loom" => include_str!("../../assets/edit-strip/SettingsLoom.svg"),
        "Send" => include_str!("../../assets/edit-strip/SettingsSend.svg"),
        "Receive" => include_str!("../../assets/edit-strip/SettingsReceive.svg"),
        "Snapshot" => include_str!("../../assets/edit-strip/SettingsSnapshot.svg"),
        "Flow" => include_str!("../../assets/edit-strip/SettingsFlow.svg"),
        "OneWay" => include_str!("../../assets/edit-strip/SettingsOneWay.svg"),
        "OneWayReceive" => include_str!("../../assets/edit-strip/SettingsOneWayReceive.svg"),
        "TwoWay" => include_str!("../../assets/edit-strip/SettingsTwoWay.svg"),
        "Export" => include_str!("../../assets/edit-strip/SettingsExport.svg"),
        "Import" => include_str!("../../assets/edit-strip/SettingsImport.svg"),
        "Qr" => include_str!("../../assets/edit-strip/SettingsQr.svg"),
        "Link" => include_str!("../../assets/edit-strip/SettingsLink.svg"),
        "Devices" => include_str!("../../assets/edit-strip/SettingsDevices.svg"),
        "Groups" => include_str!("../../assets/edit-strip/SettingsGroups.svg"),
        "Friends" => include_str!("../../assets/edit-strip/SettingsFriends.svg"),
        "Copy" => include_str!("../../assets/edit-strip/SettingsCopy.svg"),
        "Unlink" => include_str!("../../assets/edit-strip/SettingsUnlink.svg"),
        "Source" => include_str!("../../assets/edit-strip/SettingsSource.svg"),
        "QrOut" => include_str!("../../assets/edit-strip/SettingsQrOut.svg"),
        "LinkOut" => include_str!("../../assets/edit-strip/SettingsLinkOut.svg"),
        "QrIn" => include_str!("../../assets/edit-strip/SettingsQrIn.svg"),
        "LinkIn" => include_str!("../../assets/edit-strip/SettingsLinkIn.svg"),
        "PolicyAuto" => include_str!("../../assets/edit-strip/SettingsPolicyAuto.svg"),
        "PolicyConfirm" => include_str!("../../assets/edit-strip/SettingsPolicyConfirm.svg"),
        "PolicyReject" => include_str!("../../assets/edit-strip/SettingsPolicyReject.svg"),
        "PolicyPaused" => include_str!("../../assets/edit-strip/SettingsPolicyPaused.svg"),
        "KeepLocal" => include_str!("../../assets/edit-strip/SettingsKeepLocal.svg"),
        "UseRemote" => include_str!("../../assets/edit-strip/SettingsUseRemote.svg"),
        "RetryEdit" => include_str!("../../assets/edit-strip/SettingsRetryEdit.svg"),
        "Retry" => include_str!("../../assets/edit-strip/SettingsRetry.svg"),
        "Cancel" => include_str!("../../assets/edit-strip/SettingsCancel.svg"),
        "Conflict" => include_str!("../../assets/edit-strip/SettingsConflict.svg"),
        _ => unreachable!("Unknown sidebar icon"),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
mod tests {
    use super::*;
    use resvg::{tiny_skia, usvg};

    const ACTIONS: &[&str] = &[
        "QrOut",
        "LinkOut",
        "QrIn",
        "LinkIn",
        "PolicyAuto",
        "PolicyConfirm",
        "PolicyReject",
        "PolicyPaused",
        "KeepLocal",
        "UseRemote",
        "RetryEdit",
        "Retry",
        "Cancel",
        "Conflict",
    ];

    #[test]
    fn projection_sidebar_icons_validate_and_remain_distinct() {
        let existing = [
            "Loom",
            "Send",
            "Receive",
            "Snapshot",
            "Flow",
            "OneWay",
            "OneWayReceive",
            "TwoWay",
            "Export",
            "Import",
            "Qr",
            "Link",
            "Devices",
            "Groups",
            "Friends",
            "Copy",
            "Unlink",
            "Source",
        ];
        let mut seen = Vec::new();
        for &name in existing.iter().chain(ACTIONS) {
            let glyph = icon(name);
            glyph.validate().unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert!(!seen.contains(&glyph), "duplicate sidebar icon: {name}");
            seen.push(glyph);
        }
    }

    // Compare coverage, not XML differences or theme-specific colors.
    fn mask(name: &str, size: u32) -> Vec<u8> {
        let tree = usvg::Tree::from_str(source(name), &Default::default()).unwrap();
        let mut pixels = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        resvg::render_checked(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        )
        .unwrap();
        pixels.data().chunks_exact(4).map(|p| p[3]).collect()
    }

    #[test]
    fn projection_action_silhouettes_keep_direction_and_policy_caret_at_sidebar_sizes() {
        for size in [16, 18] {
            let mut seen = Vec::new();
            for &name in ACTIONS {
                let coverage = mask(name, size);
                let side = size as usize;
                let ink = |x: usize, y: usize| coverage[y * side + x] > 96;
                let case = format!("{name} at {size}px");
                assert!(coverage.iter().any(|&a| a > 96), "blank: {case}");
                assert!(!seen.contains(&coverage), "duplicate: {case}");
                if name.starts_with("Policy") {
                    let edge = side * 3 / 4;
                    assert!(
                        (edge..side).any(|y| (edge..side).any(|x| ink(x, y))),
                        "missing menu caret: {case}"
                    );
                }
                if matches!(name, "QrOut" | "QrIn" | "LinkOut" | "LinkIn") {
                    // The arrowhead has a vertical stroke at exactly one end of the shaft.
                    let stem = |x| (side / 4..side * 3 / 8).all(|y| ink(x, y));
                    let outward = name.ends_with("Out");
                    assert_eq!(
                        (stem(side * 7 / 12), stem(side - 2)),
                        (!outward, outward),
                        "wrong arrow: {case}"
                    );
                }
                seen.push(coverage);
            }
        }
    }
}
