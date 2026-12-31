//! Preview stage and footer template controls, independent of export draft state.
use super::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, DeleteObject, DrawTextW, EndPaint, InvalidateRect, LineTo, MoveToEx,
    SelectObject, SetBkMode, SetTextColor, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    HDC, HGDIOBJ, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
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
        (
            ORIGINAL_DRAFT as u16,
            0x80,
            btn,
            300,
            51,
            67,
            14,
            tr("export-use-original"),
        ),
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
            70,
            11,
            "",
        ),
        (
            OVERWRITE_ID as u16,
            0x80,
            WS_TABSTOP.0 | BS_CHECKBOX as u32,
            298,
            footer_y - 22,
            70,
            14,
            tr("export-overwrite"),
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

// Keep a real check box (BM_GETCHECK, keyboard, accessibility) instead of an
// owner-draw push button. The default themed caption is unreadable on Graphite dark.
pub(in super::super) unsafe fn install_checkbox(hwnd: HWND) -> windows::core::Result<()> {
    let control = GetDlgItem(Some(hwnd), OVERWRITE_ID)?;
    SetWindowSubclass(control, Some(checkbox), OVERWRITE_ID as usize, 0).ok()
}

unsafe extern "system" fn checkbox(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PRINTCLIENT if wp.0 != 0 => {
            draw_checkbox(h, HDC(wp.0 as _));
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            if !dc.is_invalid() {
                draw_checkbox(h, dc);
            }
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(checkbox), id);
        }
        _ => {}
    }
    let result = DefSubclassProc(h, msg, wp, lp);
    if matches!(
        msg,
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | BM_SETCHECK | BM_SETSTATE
    ) {
        let _ = InvalidateRect(Some(h), None, false);
    }
    result
}

unsafe fn draw_checkbox(h: HWND, dc: HDC) {
    use modal_shell::{aa, bgr, px};
    use neuro_mini_ui::theme::{Face, Graphite, Interaction};
    let mut bounds = RECT::default();
    if GetClientRect(h, &mut bounds).is_err() {
        return;
    }
    let theme = modal_shell::theme(h).unwrap_or(Graphite::Dark);
    let c = theme.colors();
    let on = SendMessageW(h, BM_GETCHECK, None, None).0 == 1;
    let enabled = IsWindowEnabled(h).as_bool();
    let state = if !enabled {
        Interaction::Disabled
    } else if SendMessageW(h, BM_GETSTATE, None, None).0 & 4 != 0 {
        Interaction::Pressed
    } else {
        Interaction::Idle
    };
    let style = theme.style(Face::Switch { on }, state, GetFocus() == h);
    let _ = neuro_mini_ui::paint_batch::control(dc, bounds, |mem| {
        aa::fill(mem, bounds, c.panel);
        let size = px(h, 15).min(bounds.bottom);
        let top = (bounds.bottom - size) / 2;
        let square = RECT {
            left: 1,
            top,
            right: 1 + size,
            bottom: top + size,
        };
        aa::rounded(
            mem,
            square,
            px(h, 3),
            style.fill,
            style.focus.map_or(style.edge, |f| f.0),
        );
        if on {
            let pen = CreatePen(PS_SOLID, px(h, 2), bgr(style.ink));
            if !pen.is_invalid() {
                let prev = SelectObject(mem, pen.into());
                let _ = MoveToEx(mem, 1 + size / 5, top + size / 2, None);
                let _ = LineTo(mem, 1 + size * 2 / 5, top + size * 7 / 10);
                let _ = LineTo(mem, 1 + size * 4 / 5, top + size * 3 / 10);
                SelectObject(mem, prev);
                let _ = DeleteObject(pen.into());
            }
        }
        let font = SendMessageW(h, WM_GETFONT, None, None);
        let prev = SelectObject(mem, HGDIOBJ(font.0 as _));
        SetBkMode(mem, TRANSPARENT);
        SetTextColor(mem, bgr(if enabled { c.text } else { c.muted }));
        let mut text = [0; 128];
        let len = GetWindowTextW(h, &mut text) as usize;
        let mut area = RECT {
            left: square.right + px(h, 6),
            ..bounds
        };
        DrawTextW(
            mem,
            &mut text[..len],
            &mut area,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(mem, prev);
        Ok(())
    });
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
