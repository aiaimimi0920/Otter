//! Owned chrome for the two export modals. Keep native combo/edit keyboard,
//! IME and list semantics; customize only their presentation.
use super::*;
// Only the isolated button rendering fixture uses this painter. The modal
// shell routes production buttons through neuro_mini_ui.
#[cfg(test)]
#[path = "export_dialog_button.rs"]
pub(in crate::desktop) mod button;
pub(in crate::desktop) const TITLE: u16 = 350;
pub(in crate::desktop) fn palette(hwnd: HWND) -> neuro_mini_ui::Palette {
    let mut p = neuro_mini_ui::Palette::default();
    if let Some(theme) = unsafe { crate::desktop::modal_shell::theme(hwnd) } {
        let c = theme.colors();
        p.surface = c.background;
        p.control = c.control;
        p.text = c.text;
        p.muted = c.muted;
        p.signal = c.accent;
    }
    p
}
pub(in crate::desktop) unsafe fn install(h: HWND, combos: &[i32]) -> Result<()> {
    for id in combos {
        if let Ok(combo) = GetDlgItem(Some(h), *id) {
            SetWindowSubclass(combo, Some(field), 0x4f44, 0).ok()?;
        }
    }
    Ok(())
}
pub(in crate::desktop) unsafe fn lossy_warning(item: &DRAWITEMSTRUCT) {
    use crate::desktop::modal_shell::{aa, px, BG_CARD};
    let dc = item.hDC;
    let mut bounds = item.rcItem;
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    let colors = crate::desktop::modal_shell::theme(item.hwndItem).map(|t| t.colors());
    aa::fill(dc, bounds, colors.map_or(BG_CARD, |c| c.panel));
    aa::rounded(
        dc,
        bounds,
        px(item.hwndItem, 6),
        colors.map_or(0x332718, |c| c.low),
        colors.map_or(0x6b4e23, |c| c.edge),
    );
    bounds.left += px(item.hwndItem, 8);
    bounds.right -= px(item.hwndItem, 8);
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    if font.0 != 0 {
        SelectObject(dc, HGDIOBJ(font.0 as _));
    }
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, color(colors.map_or(0xfbbf24, |c| c.accent)));
    let mut text: Vec<u16> = crate::ui_text::text("export-lsb-lossy-hint")
        .encode_utf16()
        .collect();
    DrawTextW(
        dc,
        &mut text,
        &mut bounds,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    let _ = RestoreDC(dc, saved);
}

/// Separate the preview canvas from the form without painting into the image itself.
pub(in crate::desktop) unsafe fn preview(
    item: &DRAWITEMSTRUCT,
    image: Option<&crate::desktop::image::Image>,
) {
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    let previous = SetDCBrushColor(item.hDC, color(palette(item.hwndItem).control));
    FillRect(item.hDC, &item.rcItem, brush);
    let mut inset = *item;
    let margin = (windows::Win32::UI::HiDpi::GetDpiForWindow(item.hwndItem).max(96) / 12) as i32;
    inset.rcItem.left += margin;
    inset.rcItem.top += margin;
    inset.rcItem.right -= margin;
    inset.rcItem.bottom -= margin;
    if inset.rcItem.left < inset.rcItem.right && inset.rcItem.top < inset.rcItem.bottom {
        use crate::desktop::modal_shell::{aa, px, BORDER_CARD};
        let dc = item.hDC;
        let stage = inset.rcItem;
        let cell = px(item.hwndItem, 8);
        let colors = crate::desktop::modal_shell::theme(item.hwndItem).map(|t| t.colors());
        aa::fill(dc, stage, colors.map_or(0x181c24, |c| c.low));
        SetDCBrushColor(dc, color(colors.map_or(0x202631, |c| c.line)));
        for (row, y) in (stage.top..stage.bottom).step_by(cell as usize).enumerate() {
            for x in (stage.left + if row % 2 == 0 { cell } else { 0 }..stage.right)
                .step_by((cell * 2) as usize)
            {
                FillRect(
                    dc,
                    &RECT {
                        left: x,
                        top: y,
                        right: (x + cell).min(stage.right),
                        bottom: (y + cell).min(stage.bottom),
                    },
                    brush,
                );
            }
        }
        crate::desktop::thumbnail_display::paint_pixels(&inset, image);
        let frame_rc = RECT {
            left: stage.left - 1,
            top: stage.top - 1,
            right: stage.right + 1,
            bottom: stage.bottom + 1,
        };
        SetDCBrushColor(dc, color(colors.map_or(BORDER_CARD, |c| c.edge)));
        FrameRect(dc, &frame_rc, brush);
    }
    SetDCBrushColor(item.hDC, previous);
}
unsafe extern "system" fn field(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    // The edit child of an editable combo asks its *combo*, not the modal,
    // for colors. Route it to the same palette as standalone numeric fields.
    if matches!(
        msg,
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC
    ) {
        if let Some(brush) = background_for(h, msg, w, l) {
            return LRESULT(brush);
        }
    }
    let pre_save = (msg == WM_PRINTCLIENT && w.0 != 0)
        .then(|| SaveDC(HDC(w.0 as *mut _)))
        .filter(|&n| n != 0);
    let res = DefSubclassProc(h, msg, w, l);
    if let Some(saved) = pre_save {
        let _ = RestoreDC(HDC(w.0 as *mut _), saved);
    }
    if (matches!(msg, WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE)
        || (msg == WM_COMMAND && matches!((w.0 >> 16) as u32, EN_SETFOCUS | EN_KILLFOCUS)))
        && IsWindow(Some(h)).as_bool()
    {
        let _ = InvalidateRect(Some(h), None, false);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(field), id);
    }
    if msg == WM_PAINT || msg == WM_PRINTCLIENT {
        let dc = if msg == WM_PAINT {
            GetDC(Some(h))
        } else {
            HDC(w.0 as *mut _)
        };
        if !dc.is_invalid() {
            let mut info = COMBOBOXINFO {
                cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
                ..Default::default()
            };
            if GetComboBoxInfo(h, &mut info).is_ok() {
                let p = palette(h);
                let saved = SaveDC(dc);
                use crate::desktop::modal_shell::{aa, px, theme};
                let enabled = IsWindowEnabled(h).as_bool();
                let focus = GetFocus();
                let focused = enabled && (focus == h || IsChild(h, focus).as_bool());
                let mut outer = RECT::default();
                if GetClientRect(h, &mut outer).is_ok() {
                    let clip = SaveDC(dc);
                    if clip != 0 {
                        // Native item text, selection and the editable child keep their original clip.
                        let r = info.rcItem;
                        let _ = ExcludeClipRect(dc, r.left, r.top, r.right, r.bottom);
                        if let Some(t) = theme(h) {
                            let c = t.colors();
                            aa::fill(dc, outer, c.panel);
                            aa::rounded(
                                dc,
                                outer,
                                px(h, 4),
                                p.control,
                                if focused { p.signal } else { c.edge },
                            );
                        } else {
                            aa::fill(dc, outer, p.control);
                            SetDCBrushColor(dc, color(if focused { p.signal } else { p.muted }));
                            FrameRect(dc, &outer, HBRUSH(GetStockObject(DC_BRUSH).0));
                        }
                        let _ = RestoreDC(dc, clip);
                    }
                } else {
                    aa::fill(dc, info.rcButton, p.control);
                }
                aa::combo_chevron(
                    dc,
                    info.rcButton,
                    px(h, 12),
                    if enabled { p.text } else { p.muted },
                );
                let _ = RestoreDC(dc, saved);
            }
            if msg == WM_PAINT {
                ReleaseDC(Some(h), dc);
            }
        }
    }
    res
}
pub(in crate::desktop) unsafe fn message(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<isize> {
    if msg == WM_SETTINGCHANGE || msg == WM_THEMECHANGED {
        let _ = RedrawWindow(
            Some(h),
            None,
            None,
            RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN,
        );
    }
    if msg == WM_ERASEBKGND && wp.0 != 0 {
        let dc = HDC(wp.0 as _);
        let mut r = RECT::default();
        if GetClientRect(h, &mut r).is_ok() {
            let prev = SetDCBrushColor(dc, color(palette(h).surface));
            FillRect(dc, &r, HBRUSH(GetStockObject(DC_BRUSH).0));
            SetDCBrushColor(dc, prev);
            return Some(1);
        }
    }
    if msg == WM_NCHITTEST {
        let mut r = RECT::default();
        if GetDlgItem(Some(h), TITLE.into())
            .and_then(|title| GetWindowRect(title, &mut r))
            .is_ok()
        {
            let pt = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            if PtInRect(&r, pt).as_bool() {
                SetWindowLongPtrW(
                    h,
                    WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32),
                    HTCAPTION as isize,
                );
                return Some(1);
            }
        }
    }
    if msg != WM_DRAWITEM || lp.0 == 0 {
        return None;
    }
    let item = &*(lp.0 as *const DRAWITEMSTRUCT);
    let title = wp.0 == TITLE as usize;
    if !title && item.CtlType != ODT_COMBOBOX {
        return None;
    }
    let p = palette(h);
    let dc = item.hDC;
    let save = SaveDC(dc);
    let font_src = if title { h } else { item.hwndItem };
    let font_msg = SendMessageW(font_src, WM_GETFONT, None, None);
    let font = if font_msg.0 != 0 {
        HGDIOBJ(font_msg.0 as *mut _)
    } else {
        GetStockObject(DEFAULT_GUI_FONT)
    };
    SelectObject(dc, font);
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let selected = !title && !disabled && item.itemState.0 & ODS_SELECTED.0 != 0;
    SetDCBrushColor(dc, color(if selected { p.text } else { p.control }));
    FillRect(dc, &item.rcItem, HBRUSH(GetStockObject(DC_BRUSH).0));
    SetTextColor(
        dc,
        color(if disabled {
            p.muted
        } else if selected {
            p.control
        } else {
            p.text
        }),
    );
    SetBkMode(dc, TRANSPARENT);
    let mut text = [0u16; 256];
    let mut n = 0;
    if title {
        n = GetWindowTextW(h, &mut text) as usize;
        // The entire title belongs to the client surface. Carry the Otter
        // signal accent through the title even when no field has focus.
        SetDCBrushColor(dc, color(p.signal));
        let accent = RECT {
            right: item.rcItem.left + 3,
            ..item.rcItem
        };
        FillRect(dc, &accent, HBRUSH(GetStockObject(DC_BRUSH).0));
    } else if item.itemID != u32::MAX {
        let id = WPARAM(item.itemID as usize);
        let size = SendMessageW(item.hwndItem, CB_GETLBTEXTLEN, Some(id), None).0;
        if (0..255).contains(&size) {
            n = SendMessageW(
                item.hwndItem,
                CB_GETLBTEXT,
                Some(id),
                Some(LPARAM(text.as_mut_ptr() as isize)),
            )
            .0
            .max(0) as usize;
        }
    }
    let mut r = item.rcItem;
    r.left += if title { 10 } else { 4 };
    DrawTextW(
        dc,
        &mut text[..n],
        &mut r,
        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    if !title && !disabled && item.itemState.0 & ODS_FOCUS.0 != 0 {
        let _ = DrawFocusRect(dc, &item.rcItem);
    }
    let _ = RestoreDC(dc, save);
    Some(1)
}
