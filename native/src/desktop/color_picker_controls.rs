//! Child EDIT/BUTTON controls, region shaping, and HEX/RGB/swatch state synchronization for the modern color inspector.
use super::{
    layout::{self, dip, inside, px, Layout},
    value::{parse_flexible_hex, same_swatch, CodeMode},
    Data,
};
use windows::{
    core::{w, Error, Result, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, Input::KeyboardAndMouse::GetFocus, WindowsAndMessaging::*},
    },
};

pub(super) const ID_HEX: i32 = 100;
pub(super) const ID_PERCENT: i32 = 101;
pub(super) const ID_PREVIEW: i32 = 102;
pub(super) const ID_PICK: i32 = 103;
pub(super) const ID_CANCEL: i32 = 104;
pub(super) const ID_APPLY: i32 = 105;
pub(super) const ID_PALETTE: i32 = 106;
pub(super) const ID_MODE: i32 = 107;
pub(super) const ID_R: i32 = 108;
pub(super) const ID_G: i32 = 109;
pub(super) const ID_B: i32 = 110;

pub(super) unsafe fn child(hwnd: HWND, id: i32) -> HWND {
    GetDlgItem(Some(hwnd), id).unwrap_or_default()
}

unsafe fn get_text(hwnd: HWND) -> String {
    if hwnd.is_invalid() {
        return String::new();
    }
    let mut buf = [0u16; 64];
    let n = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

unsafe fn set_text(hwnd: HWND, val: &str) {
    if !hwnd.is_invalid() && get_text(hwnd) != val {
        let _ = SetWindowTextW(hwnd, &HSTRING::from(val));
    }
}

pub(super) unsafe fn make_font(dpi: u32, pt: i32) -> Result<HFONT> {
    let f = CreateFontW(
        -px(pt, dpi),
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        0,
        w!("Segoe UI"),
    );
    if f.is_invalid() {
        Err(Error::from_win32())
    } else {
        Ok(font_ok(f))
    }
}

fn font_ok(f: HFONT) -> HFONT {
    f
}

pub(super) unsafe fn apply_region(hwnd: HWND, lay: Layout) -> Result<()> {
    let (w, h) = (
        lay.screen.right - lay.screen.left,
        lay.screen.bottom - lay.screen.top,
    );
    let top = if lay.above { 0 } else { px(6, lay.dpi) };
    let bot = if lay.above { h - px(6, lay.dpi) } else { h };
    let rad = px(16, lay.dpi);
    let body = CreateRoundRectRgn(0, top, w + 1, bot + 1, rad, rad);
    let base_y = if lay.above { bot - 1 } else { top + 1 };
    let apex_y = if lay.above { h } else { 0 };
    let tip = CreatePolygonRgn(
        &[
            POINT {
                x: lay.pointer_x - px(5, lay.dpi),
                y: base_y,
            },
            POINT {
                x: lay.pointer_x,
                y: apex_y,
            },
            POINT {
                x: lay.pointer_x + px(5, lay.dpi),
                y: base_y,
            },
        ],
        WINDING,
    );
    if body.is_invalid() || tip.is_invalid() {
        if !body.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(body.0));
        }
        if !tip.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(tip.0));
        }
        return Err(Error::from_win32());
    }
    let combined = CombineRgn(Some(body), Some(body), Some(tip), RGN_OR);
    let _ = DeleteObject(HGDIOBJ(tip.0));
    if combined == RGN_ERROR || SetWindowRgn(hwnd, Some(body), false) == 0 {
        let _ = DeleteObject(HGDIOBJ(body.0));
        return Err(Error::from_win32());
    }
    Ok(())
}

pub(super) unsafe fn create_controls(hwnd: HWND, data: &Data) -> Result<()> {
    let inst = HINSTANCE(GetModuleHandleW(None)?.0);
    let lay = data.layout;
    let mk =
        |id: i32, label: &str, r: RECT, edit: bool, num: bool, visible: bool| -> Result<HWND> {
            let pr = lay.to_px(r);
            let style = WS_CHILD
                | WS_TABSTOP
                | if visible { WS_VISIBLE } else { WINDOW_STYLE(0) }
                | WINDOW_STYLE(if edit {
                    (ES_AUTOHSCROLL as u32)
                        | (ES_CENTER as u32)
                        | if num { ES_NUMBER as u32 } else { 0 }
                } else {
                    BS_OWNERDRAW as u32
                });
            let h = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                if edit { w!("EDIT") } else { w!("BUTTON") },
                &HSTRING::from(label),
                style,
                pr.left,
                pr.top,
                (pr.right - pr.left).max(1),
                (pr.bottom - pr.top).max(1),
                Some(hwnd),
                Some(HMENU(id as *mut _)),
                Some(inst),
                None,
            )?;
            SendMessageW(h, WM_SETFONT, Some(WPARAM(data.font.0 as usize)), None);
            if edit {
                SendMessageW(
                    h,
                    EM_SETLIMITTEXT,
                    Some(WPARAM(if id == ID_HEX { 9 } else { 3 })),
                    None,
                );
            } else {
                crate::desktop::dialog_controls::button(h)?;
            }
            Ok(h)
        };

    if let Some(r) = lay.pick_btn() {
        mk(
            ID_PICK,
            crate::ui_text::text("color-picker-eyedropper"),
            r,
            false,
            false,
            true,
        )?;
    }
    mk(
        ID_PREVIEW,
        crate::ui_text::text("color-picker-preview-tip"),
        lay.preview_btn(),
        false,
        false,
        true,
    )?;
    mk(
        ID_MODE,
        crate::ui_text::text("color-picker-mode-toggle"),
        lay.mode_btn(),
        false,
        false,
        true,
    )?;
    let hf = lay.hex_frame();
    mk(
        ID_HEX,
        "",
        layout::rect(hf.left + 3, hf.top + 5, hf.right - hf.left - 6, 16),
        true,
        false,
        true,
    )?;
    for (id, rf) in [ID_R, ID_G, ID_B].into_iter().zip(lay.rgb_frames()) {
        mk(
            id,
            "",
            layout::rect(rf.left + 2, rf.top + 5, rf.right - rf.left - 4, 16),
            true,
            true,
            false,
        )?;
    }
    if let Some(pf) = lay.percent_frame() {
        mk(
            ID_PERCENT,
            "",
            layout::rect(pf.left + 3, pf.top + 5, pf.right - pf.left - 18, 16),
            true,
            true,
            true,
        )?;
    }
    mk(ID_PALETTE, "", lay.palette_area(), false, false, true)?;
    mk(
        ID_CANCEL,
        crate::ui_text::text("common-cancel"),
        lay.cancel_btn(),
        false,
        false,
        true,
    )?;
    mk(
        ID_APPLY,
        crate::ui_text::text("common-apply"),
        lay.apply_btn(),
        false,
        false,
        true,
    )?;
    sync_inputs(hwnd, data);
    Ok(())
}

pub(super) unsafe fn sync_inputs(hwnd: HWND, d: &Data) {
    d.updating.set(true);
    let focus = GetFocus();
    let v = d.value.get();
    let (r, g, b) = v.rgb();
    if focus != child(hwnd, ID_HEX) {
        set_text(child(hwnd, ID_HEX), &v.hex6());
    }
    for (id, val) in [(ID_R, r), (ID_G, g), (ID_B, b)] {
        let h = child(hwnd, id);
        if focus != h {
            set_text(h, &val.to_string());
        }
    }
    let pct = child(hwnd, ID_PERCENT);
    if !pct.is_invalid() && focus != pct {
        set_text(pct, &((v.a * 100.0).round() as i32).to_string());
    }
    let hex_mode = d.mode.get() == CodeMode::Hex;
    let _ = ShowWindow(
        child(hwnd, ID_HEX),
        if hex_mode { SW_SHOWNOACTIVATE } else { SW_HIDE },
    );
    for id in [ID_R, ID_G, ID_B] {
        let _ = ShowWindow(
            child(hwnd, id),
            if hex_mode { SW_HIDE } else { SW_SHOWNOACTIVATE },
        );
    }
    d.updating.set(false);
    let _ = InvalidateRect(Some(hwnd), None, false);
    for id in [ID_PREVIEW, ID_MODE, ID_PALETTE] {
        let h = child(hwnd, id);
        if !h.is_invalid() {
            let _ = InvalidateRect(Some(h), None, false);
        }
    }
}

pub(super) unsafe fn on_edit_change(hwnd: HWND, d: &Data, id: i32, event: u16) {
    if d.updating.get() || event != EN_CHANGE as u16 {
        return;
    }
    let mut v = d.value.get();
    match id {
        ID_HEX => {
            let Some((r, g, b, a)) = parse_flexible_hex(&get_text(child(hwnd, ID_HEX))) else {
                return;
            };
            v.load_rgb(r, g, b);
            if let Some(alpha) = a.filter(|_| d.layout.allow_alpha) {
                v.a = alpha as f32 / 255.0;
            }
            d.value.set(v);
        }
        ID_R | ID_G | ID_B => {
            let rd = |cid| {
                get_text(child(hwnd, cid))
                    .parse::<u16>()
                    .ok()
                    .map(|n| n.min(255) as u8)
            };
            let (Some(r), Some(g), Some(b)) = (rd(ID_R), rd(ID_G), rd(ID_B)) else {
                return;
            };
            v.load_rgb(r, g, b);
            d.value.set(v);
        }
        ID_PERCENT if d.layout.allow_alpha => {
            let Ok(pct) = get_text(child(hwnd, ID_PERCENT)).parse::<u16>() else {
                return;
            };
            v.a = (pct.min(100) as f32) / 100.0;
            d.value.set(v);
        }
        _ => return,
    }
    sync_inputs(hwnd, d);
}

pub(super) unsafe fn sample_drag(hwnd: HWND, d: &Data, p_dip: POINT) {
    let mut v = d.value.get();
    let norm = |n: i32, a: i32, b: i32| ((n - a) as f32 / (b - a).max(1) as f32).clamp(0.0, 1.0);
    match d.drag.get() {
        Some(0) => {
            let sv = d.layout.sv();
            v.s = norm(p_dip.x, sv.left, sv.right);
            v.v = 1.0 - norm(p_dip.y, sv.top, sv.bottom);
        }
        Some(1) => {
            let hb = d.layout.hue_bar();
            v.h = norm(p_dip.x, hb.left, hb.right) * 360.0;
        }
        Some(2) => {
            let Some(ab) = d.layout.alpha_bar() else {
                return;
            };
            v.a = norm(p_dip.x, ab.left, ab.right);
        }
        _ => return,
    }
    d.value.set(v);
    sync_inputs(hwnd, d);
}

pub(super) unsafe fn update_swatch_hover(hwnd: HWND, d: &Data, screen_pt: POINT) {
    let mut cl = screen_pt;
    if !ScreenToClient(hwnd, &mut cl).as_bool() {
        return;
    }
    let p = POINT {
        x: dip(cl.x, d.layout.dpi),
        y: dip(cl.y, d.layout.dpi),
    };
    let (mut found, mut found_del) = (None, false);
    if inside(d.layout.palette_area(), p) {
        let len = d.palette.borrow().len();
        for i in 0..=len {
            let sr = d.layout.swatch(i, d.scroll.get());
            let del = d.layout.swatch_remove(sr);
            if i < len && d.palette.borrow()[i].a != 0 && inside(del, p) {
                found = Some(i);
                found_del = true;
                break;
            }
            if inside(sr, p) {
                found = Some(i);
                break;
            }
        }
    }
    if d.hot_swatch.replace(found) != found || d.hot_remove.replace(found_del) != found_del {
        let _ = InvalidateRect(Some(child(hwnd, ID_PALETTE)), None, false);
    }
}

pub(super) unsafe fn click_palette(hwnd: HWND, d: &Data, p: POINT, right: bool) {
    let len = d.palette.borrow().len();
    for i in 0..=len {
        let sr = d.layout.swatch(i, d.scroll.get());
        let del = d.layout.swatch_remove(sr);
        if i < len && d.palette.borrow()[i].a != 0 && (inside(del, p) || (right && inside(sr, p))) {
            let removed = d.palette.borrow_mut().remove(i);
            let mut rem = d.removed.borrow_mut();
            if rem.len() < 4096 && !rem.iter().any(|c| same_swatch(*c, removed)) {
                rem.push(removed);
            }
            d.selected.set(None);
            d.scroll.set(
                d.scroll
                    .get()
                    .min(Layout::max_scroll(d.palette.borrow().len())),
            );
            break;
        }
        if !right && inside(sr, p) {
            if i == len {
                let cur = d.value.get().rgba(d.layout.allow_alpha);
                let mut pal = d.palette.borrow_mut();
                if pal.len() < 4096 && !pal.iter().any(|c| same_swatch(*c, cur)) {
                    pal.push(cur);
                    d.selected.set(Some(pal.len() - 1));
                }
            } else {
                let chosen = d.palette.borrow()[i];
                let mut v = d.value.get();
                v.load_rgba(chosen, d.layout.allow_alpha);
                d.value.set(v);
                d.selected.set(Some(i));
            }
            break;
        }
    }
    sync_inputs(hwnd, d);
}
