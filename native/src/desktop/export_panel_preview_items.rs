//! Preview stage and footer template controls, independent of export draft state.
use super::*;
pub(super) fn header() -> Vec<(u16, u16, u32, u16, u16, u16, u16, &'static str)> {
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    vec![
        (
            modal_shell::TITLE_ID,
            0x82,
            0x000D,
            2,
            2,
            344,
            20,
            tr("export-title"),
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 360, 4, 16, 16, ""),
    ]
}
pub(super) fn items(
    footer_y: u16,
    preview_h: u16,
) -> Vec<(u16, u16, u32, u16, u16, u16, u16, &'static str)> {
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    vec![
        // Right Column: Live Image Preview Stage
        (
            PREVIEW_HEADING as u16,
            0x82,
            0,
            226,
            36,
            54,
            11,
            tr("export-preview-heading"),
        ),
        (
            PREVIEW_AFTER as u16,
            0x80,
            btn,
            283,
            34,
            41,
            14,
            tr("export-after"),
        ),
        (
            PREVIEW_BEFORE as u16,
            0x80,
            btn,
            326,
            34,
            41,
            14,
            tr("export-before"),
        ),
        (PREVIEW_ID as u16, 0x82, 0x000D, 226, 52, 142, preview_h, ""),
        (
            PREVIEW_EXTENT as u16,
            0x82,
            0,
            226,
            footer_y - 20,
            52,
            11,
            "",
        ),
        (
            STATUS_LABEL_ID as u16,
            0x82,
            0x4200, // SS_LEFT | SS_CENTERIMAGE | SS_ENDELLIPSIS
            8,
            footer_y + 5,
            232,
            18,
            "",
        ),
        (
            IDCANCEL.0 as u16,
            0x80,
            btn,
            246,
            footer_y + 5,
            56,
            18,
            tr("common-cancel"),
        ),
        (
            IDOK.0 as u16,
            0x80,
            btn,
            308,
            footer_y + 5,
            68,
            18,
            tr("export-confirm-button"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_save_dialog_preview_controls_preserve_bounds_and_order() {
        for long in [false, true] {
            let footer = compute(LayoutFlags {
                long,
                ..Default::default()
            })
            .footer_y as u16;
            let mut controls = header();
            controls.extend(items(footer, footer - 76));
            let mut ids = std::collections::HashSet::new();
            for &(id, _, _, x, y, w, h, _) in &controls {
                assert!(ids.insert(id), "duplicate control {id}");
                assert!(w > 0 && h > 0, "empty control {id}");
                assert!(
                    x + w <= MODAL_W as u16 && y + h <= footer + 28,
                    "outside modal: {id}"
                );
            }
            assert_eq!(controls[0].0, modal_shell::TITLE_ID);
            assert_eq!(controls[1].0, modal_shell::CLOSE_ID);
            let status = controls
                .iter()
                .find(|item| item.0 == STATUS_LABEL_ID as u16)
                .unwrap();
            let cancel = controls
                .iter()
                .find(|item| item.0 == IDCANCEL.0 as u16)
                .unwrap();
            assert_eq!((status.4, status.6), (cancel.4, cancel.6));
            assert!(status.3 + status.5 < cancel.3);
            assert_eq!(controls.last().unwrap().0, IDOK.0 as u16);
        }
    }
}
