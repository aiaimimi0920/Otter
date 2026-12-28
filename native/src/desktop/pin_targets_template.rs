//! Declarative control template for the target-selection popup; Window manages layout and business state.
use super::*;
unsafe fn refresh(hwnd: HWND) -> Result<()> {
    SetWindowTextW(
        hwnd,
        &HSTRING::from(crate::ui_text::text("pin-projection-targets")),
    )?;
    for (control, id) in [
        (scroll::ID, "pin-target-scroll"),
        (4, "pin-target-all"),
        (3, "pin-target-refresh"),
        (1, "pin-target-confirm"),
    ] {
        SetDlgItemTextW(hwnd, control, &HSTRING::from(crate::ui_text::text(id)))?;
    }
    Ok(())
}
pub(super) unsafe fn refresh_if_changed(model: &Model, hwnd: HWND) {
    if model.language.get() == crate::ui_text::current_language() {
        return;
    }
    match refresh(hwnd) {
        Ok(()) => model.language.set(crate::ui_text::current_language()),
        Err(error) => eprintln!("native-target-language: {error}"),
    }
}
pub(super) fn template() -> Vec<u32> {
    fn dword(out: &mut Vec<u16>, v: u32) {
        out.extend([v as u16, (v >> 16) as u16]);
    }
    fn text(out: &mut Vec<u16>, v: &str) {
        out.extend(v.encode_utf16());
        out.push(0);
    }
    let mut out = Vec::new();
    dword(&mut out, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dword(&mut out, WS_EX_TOOLWINDOW.0);
    out.extend([6, 0, 0, 176, 200, 0, 0]);
    text(&mut out, crate::ui_text::text("pin-projection-targets"));
    out.push(9);
    text(&mut out, "Microsoft YaHei UI");
    for (id, class, style, label) in [
        (
            scroll::ID as u16,
            0x82,
            windows::Win32::System::SystemServices::SS_OWNERDRAW.0
                | windows::Win32::System::SystemServices::SS_NOTIFY.0,
            crate::ui_text::text("pin-target-scroll"),
        ),
        (
            4,
            0x80,
            WS_TABSTOP.0 | BS_OWNERDRAW as u32,
            crate::ui_text::text("pin-target-all"),
        ),
        (
            3,
            0x80,
            WS_TABSTOP.0 | BS_OWNERDRAW as u32,
            crate::ui_text::text("pin-target-refresh"),
        ),
        (
            1,
            0x80,
            WS_TABSTOP.0 | BS_OWNERDRAW as u32,
            crate::ui_text::text("pin-target-confirm"),
        ),
        (
            11,
            0x82,
            windows::Win32::System::SystemServices::SS_ENDELLIPSIS.0,
            "",
        ),
        (
            LIST as u16,
            0x83,
            WS_TABSTOP.0
                | LBS_NOTIFY as u32
                | LBS_MULTIPLESEL as u32
                | LBS_OWNERDRAWFIXED as u32
                | LBS_HASSTRINGS as u32
                | LBS_NOINTEGRALHEIGHT as u32,
            "",
        ),
    ] {
        if out.len() % 2 != 0 {
            out.push(0);
        }
        dword(&mut out, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dword(&mut out, 0);
        out.extend([0, 0, 1, 1, id, 0xffff, class]);
        text(&mut out, label);
        out.push(0);
    }
    if out.len() % 2 != 0 {
        out.push(0);
    }
    out.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}

pub(super) unsafe fn draw(m: &Model, item: &windows::Win32::UI::Controls::DRAWITEMSTRUCT) {
    use windows::Win32::{
        Graphics::Gdi::*,
        UI::{Controls::*, HiDpi::GetDpiForWindow},
    };
    if item.CtlID == scroll::ID as u32 {
        scroll::paint(item);
        return;
    }
    if item.CtlID != LIST as u32 {
        crate::desktop::dialog_controls::draw_action_button(item);
        return;
    }
    let palette = crate::desktop::strip_theme::current().colors();
    let row = m.rows.borrow().get(item.itemID as usize).cloned();
    let hovered = m.hover.get() == Some(item.itemID as usize);
    let active = item.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0 || hovered;
    let bg = if active {
        palette.control
    } else {
        palette.background
    };
    SetDCBrushColor(item.hDC, color(bg));
    FillRect(item.hDC, &item.rcItem, HBRUSH(GetStockObject(DC_BRUSH).0));
    let Some(row) = row else { return };
    let _ = SetBkMode(item.hDC, TRANSPARENT);
    let enabled = row.enabled;
    let _ = SetTextColor(
        item.hDC,
        color(if enabled { palette.text } else { palette.muted }),
    );
    let mut rect = item.rcItem;
    let mut text = {
        let dpi = GetDpiForWindow(item.hwndItem).max(96) as i32;
        let size = 14 * dpi / 96;
        let left = rect.left + 6 * dpi / 96;
        let top = (rect.top + rect.bottom - size) / 2;
        let mark = RECT {
            left,
            top,
            right: left + size,
            bottom: top + size,
        };
        SetDCBrushColor(
            item.hDC,
            color(if row.checked && enabled {
                palette.accent
            } else if enabled {
                palette.text
            } else {
                palette.muted
            }),
        );
        FrameRect(item.hDC, &mark, HBRUSH(GetStockObject(DC_BRUSH).0));
        if row.checked {
            let _ = SetTextColor(
                item.hDC,
                color(if enabled {
                    palette.accent
                } else {
                    palette.muted
                }),
            );
            let mut check = "✓".encode_utf16().collect::<Vec<_>>();
            let mut bounds = mark;
            DrawTextW(
                item.hDC,
                &mut check,
                &mut bounds,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let _ = SetTextColor(
                item.hDC,
                color(if enabled { palette.text } else { palette.muted }),
            );
        }
        rect.left = mark.right + 6 * dpi / 96;
        row.name.encode_utf16().collect::<Vec<_>>()
    };
    if text.is_empty() {
        return;
    }
    DrawTextW(
        item.hDC,
        &mut text,
        &mut rect,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}
