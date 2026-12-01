//! Owned chrome for the two export modals. Keep native combo/edit keyboard,
//! IME and list semantics; customize only their presentation.
use super::*;
#[path = "export_dialog_button.rs"]
pub(in crate::desktop) mod button;
use windows::core::w;
use windows::Win32::System::Registry::*;
pub(in crate::desktop) const TITLE: u16 = 350;
const LIGHT: windows::core::PCWSTR = w!("Otter.Export.Light");
pub(in crate::desktop) unsafe fn palette(h: HWND) -> neuro_mini_ui::Palette {
    let mut p = neuro_mini_ui::Palette::default();
    if !GetPropW(GetAncestor(h, GA_ROOT), LIGHT).is_invalid() {
        use crate::desktop::surface_control_colors as c;
        p.surface = color(c::FOCUS_SURFACE.0).0;
        p.text = color(c::FOCUS_INK.0).0;
        p.muted = color(c::FOCUS_MUTED.0).0;
        p.control = 0xffffff;
        p.signal = p.text;
    }
    p
}
unsafe fn refresh(h: HWND) {
    let mut value = 0u32;
    let mut size = 4;
    let ok = RegGetValueW(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("AppsUseLightTheme"),
        RRF_RT_REG_DWORD,
        None,
        Some((&mut value as *mut u32).cast()),
        Some(&mut size),
    )
    .is_ok();
    if ok && value == 1 {
        let _ = SetPropW(h, LIGHT, Some(HANDLE(1usize as *mut _)));
    } else {
        let _ = RemovePropW(h, LIGHT);
    }
}
pub(in crate::desktop) unsafe fn install(h: HWND, combos: &[i32]) -> Result<()> {
    refresh(h);
    for id in combos {
        if let Ok(combo) = GetDlgItem(Some(h), *id) {
            SetWindowSubclass(combo, Some(field), 0x4f44, 0).ok()?;
        }
    }
    Ok(())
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
                let font_msg = SendMessageW(h, WM_GETFONT, None, None);
                let font = if font_msg.0 != 0 {
                    HGDIOBJ(font_msg.0 as *mut _)
                } else {
                    GetStockObject(DEFAULT_GUI_FONT)
                };
                SelectObject(dc, font);
                let mut outer = RECT::default();
                let has_outer = GetClientRect(h, &mut outer).is_ok();
                if has_outer {
                    let clip = SaveDC(dc);
                    let _ = ExcludeClipRect(
                        dc,
                        info.rcItem.left,
                        info.rcItem.top,
                        info.rcItem.right,
                        info.rcItem.bottom,
                    );
                    SetDCBrushColor(dc, color(p.control));
                    FillRect(dc, &outer, HBRUSH(GetStockObject(DC_BRUSH).0));
                    let _ = RestoreDC(dc, clip);
                } else {
                    SetDCBrushColor(dc, color(p.control));
                    FillRect(dc, &info.rcButton, HBRUSH(GetStockObject(DC_BRUSH).0));
                }
                let mut r = info.rcButton;
                SetBkMode(dc, TRANSPARENT);
                let enabled = IsWindowEnabled(h).as_bool();
                SetTextColor(dc, color(if enabled { p.text } else { p.muted }));
                DrawTextW(
                    dc,
                    &mut [0x25be],
                    &mut r,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                if has_outer {
                    let focus = GetFocus();
                    let focused = enabled && (focus == h || IsChild(h, focus).as_bool());
                    SetDCBrushColor(dc, color(if focused { p.signal } else { p.muted }));
                    FrameRect(dc, &outer, HBRUSH(GetStockObject(DC_BRUSH).0));
                }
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
        refresh(h);
        let _ = RedrawWindow(
            Some(h),
            None,
            None,
            RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN,
        );
    }
    if msg == WM_NCDESTROY {
        let _ = RemovePropW(h, LIGHT);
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
