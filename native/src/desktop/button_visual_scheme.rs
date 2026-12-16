//! Win32 owner-draw button interceptor routing toolbars and PinSettings controls through Scheme B visual primitives.
#[path = "button_visual_primitives.rs"]
pub(in crate::desktop) mod primitives;
#[path = "button_visual_status_well.rs"]
mod status_well;

use super::pin_layer_tree_paint::with_d2d;
pub(in crate::desktop) use primitives::{
    d2d_color, draw_toggle_cell, draw_trigger_pill, Role, SegmentPos, SIGNAL, SURFACE,
    TOGGLE_HOT_FG, TOGGLE_OFF_FG, TRIGGER_FG,
};
use primitives::{draw_tab_cell, TAB_HOT_FG, TAB_IDLE_FG};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::Common::*, Gdi::*},
        UI::{
            Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::IsWindowEnabled,
            Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

const TOOLBAR_SUBCLASS: usize = 0x4f54_4256;
const HOVER_PROP: windows::core::PCWSTR = w!("NeuroMini.Button.Hover");

fn px(v: i32, dpi: u32) -> i32 {
    ((i64::from(v) * i64::from(dpi.max(96)) + 48) / 96) as i32
}

pub(in crate::desktop) unsafe fn attach_toolbar(panel: HWND) -> Result<()> {
    let mut old = 0;
    if !GetWindowSubclass(panel, Some(toolbar_proc), TOOLBAR_SUBCLASS, Some(&mut old)).as_bool() {
        SetWindowSubclass(panel, Some(toolbar_proc), TOOLBAR_SUBCLASS, 0).ok()?;
    }
    Ok(())
}

unsafe extern "system" fn toolbar_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(toolbar_proc), id);
        }
        WM_DRAWITEM if lp.0 != 0 => {
            let item = &*(lp.0 as *const DRAWITEMSTRUCT);
            let raw_id = item.CtlID as u16;
            let base_id = raw_id & 0x7fff;
            let role = if matches!(
                base_id,
                0x1007 | 0x1008 | 0x6300
                    ..=0x6307 | super::overlay_board::ID_CLEAR | super::overlay_board::ID_SAVE_PIN
            ) {
                Role::Trigger { primary: false }
            } else {
                Role::Toggle
            };
            if paint_owner_draw(hwnd, msg, wp, item, role, true, raw_id & 0x8000 != 0) {
                return LRESULT(1);
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(in crate::desktop) fn classify_property_field(field_id: u16, active_tab: u16) -> Option<Role> {
    use super::pin_settings::{
        BORDER, FIT, FLIP_X, FLIP_Y, PIXEL_CRISP, PIXEL_GRID, ROTATE_CCW, ROTATE_CW, TAB_LAYERS,
        TAB_NODE, TAB_SETTINGS,
    };
    Some(match field_id {
        TAB_SETTINGS => Role::Tab {
            pos: SegmentPos::Left,
            active: active_tab == TAB_SETTINGS,
        },
        TAB_LAYERS => Role::Tab {
            pos: SegmentPos::Middle,
            active: active_tab == TAB_LAYERS,
        },
        TAB_NODE => Role::Tab {
            pos: SegmentPos::Right,
            active: active_tab == TAB_NODE,
        },
        FLIP_X | FLIP_Y | BORDER | PIXEL_CRISP | PIXEL_GRID | 202 | 203 | 205 | 206 | 212 => {
            Role::Toggle
        }
        FIT | ROTATE_CCW | ROTATE_CW | 109 | 110 | 201 | 208..=211 | 218 | 222..=228 => {
            Role::Trigger { primary: false }
        }
        _ => return None,
    })
}

pub(in crate::desktop) unsafe fn paint_property_item(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    item: &DRAWITEMSTRUCT,
    active_tab: u16,
) -> bool {
    if item.CtlID % 4 != 0 {
        return false;
    }
    let field_id = (item.CtlID / 4) as u16;
    if status_well::paint(hwnd, item, field_id) {
        return true;
    }
    let Some(role) = classify_property_field(field_id, active_tab) else {
        return false;
    };
    paint_owner_draw(hwnd, msg, wp, item, role, false, false)
}

unsafe fn paint_owner_draw(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    item: &DRAWITEMSTRUCT,
    role: Role,
    toolbar: bool,
    corner: bool,
) -> bool {
    let w = item.rcItem.right - item.rcItem.left;
    let h = item.rcItem.bottom - item.rcItem.top;
    if w <= 0 || h <= 0 {
        return false;
    }
    let dc = CreateCompatibleDC(Some(item.hDC));
    if dc.is_invalid() {
        return false;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let Ok(dib) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(dc);
        return false;
    };
    if dib.is_invalid() || bits.is_null() {
        if !dib.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(dib.0));
        }
        let _ = DeleteDC(dc);
        return false;
    }
    let old = SelectObject(dc, HGDIOBJ(dib.0));
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let mut draw = *item;
    draw.hDC = dc;
    draw.rcItem = local;
    DefSubclassProc(hwnd, msg, wp, LPARAM(&draw as *const _ as isize));
    let _ = GdiFlush();

    let dpi = GetDpiForWindow(hwnd).max(96);
    let s = dpi as f32 / 96.0;
    let enabled = IsWindowEnabled(item.hwndItem).as_bool();
    let pressed = (item.itemState.0 & ODS_SELECTED.0 != 0) && enabled;
    let focus = item.itemState.0 & ODS_FOCUS.0 != 0;
    let hot = !GetPropW(item.hwndItem, HOVER_PROP).is_invalid() && enabled;

    let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (w * h) as usize);
    let detected_active = match role {
        Role::Tab { active, .. } => active,
        _ => pixels
            .iter()
            .any(|px| px[1] > px[0].saturating_add(12) && px[1] > 48),
    };

    let full_size = px(28, dpi);
    let (ox, oy, fw, fh) = if toolbar {
        (
            if corner { w - full_size } else { 0 },
            if corner { h - full_size } else { 0 },
            full_size,
            full_size,
        )
    } else {
        (0, 0, w, h)
    };

    let src_bg_g = if detected_active && !matches!(role, Role::Tab { .. }) {
        59.0f32
    } else if (hot && toolbar) || pressed {
        40.0f32
    } else {
        32.0f32
    };
    let src_fg_g = if detected_active && !matches!(role, Role::Tab { .. }) {
        255.0f32
    } else if !enabled {
        if toolbar {
            81.0f32
        } else {
            154.0f32
        }
    } else if toolbar && !hot {
        201.0f32
    } else {
        248.0f32
    };
    let denom = (src_fg_g - src_bg_g).max(24.0);
    let border_inset = if toolbar { 3.7 * s } else { 2.0 * s };
    let strip_old_border = detected_active || focus;

    let mut fg_alpha = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let fx = (x - ox) as f32;
            let fy = (y - oy) as f32;
            let in_caret = toolbar
                && fx >= fw as f32 - 10.5 * s
                && fx <= fw as f32 - 1.8 * s
                && fy >= fh as f32 - 8.5 * s
                && fy <= fh as f32 - 3.5 * s;
            let near_edge = fx < border_inset
                || fx > fw as f32 - border_inset
                || fy < border_inset
                || fy > fh as f32 - border_inset;
            if fx < 1.0 * s
                || fx > fw as f32 - 1.0 * s
                || fy < 1.0 * s
                || fy > fh as f32 - 1.0 * s
                || (strip_old_border && near_edge && !in_caret)
            {
                continue;
            }
            let g = pixels[(y * w + x) as usize][1] as f32;
            if g > src_bg_g + 2.0 {
                fg_alpha[(y * w + x) as usize] =
                    (((g - src_bg_g) / denom).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }

    let pad = if toolbar { 2.0 * s } else { 0.5 * s };
    let face = D2D_RECT_F {
        left: ox as f32 + pad,
        top: oy as f32 + pad,
        right: (ox + fw) as f32 - pad,
        bottom: (oy + fh) as f32 - pad,
    };

    let painted = with_d2d(|rt| {
        if rt.BindDC(dc, &local).is_err() {
            return;
        }
        let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(SURFACE, 1.0), None) else {
            return;
        };
        rt.BeginDraw();
        rt.Clear(Some(&d2d_color(SURFACE, 1.0)));
        match role {
            Role::Tab { pos, active } => {
                draw_tab_cell(rt, &brush, w as f32, h as f32, s, pos, active);
            }
            Role::Toggle => {
                draw_toggle_cell(rt, &brush, face, s, detected_active, hot, enabled);
            }
            Role::Trigger { primary } => {
                draw_trigger_pill(rt, &brush, face, s, primary, hot, pressed, enabled);
            }
        }
        let _ = rt.EndDraw(None, None);
    });
    let _ = GdiFlush();

    if painted {
        let fg_rgb = match role {
            Role::Tab { active: true, .. } => SIGNAL,
            Role::Tab { active: false, .. } => {
                if hot {
                    TAB_HOT_FG
                } else {
                    TAB_IDLE_FG
                }
            }
            Role::Toggle => {
                if detected_active {
                    SIGNAL
                } else if hot {
                    TOGGLE_HOT_FG
                } else {
                    TOGGLE_OFF_FG
                }
            }
            Role::Trigger { primary: true } => SURFACE,
            Role::Trigger { primary: false } => {
                if pressed {
                    0xffffff
                } else {
                    TRIGGER_FG
                }
            }
        };
        let fg_scale = if enabled || matches!(role, Role::Tab { active: true, .. }) {
            1.0f32
        } else {
            0.42f32
        };
        let dy = if matches!(role, Role::Trigger { .. }) && pressed {
            (1.0 * s).round().max(1.0) as i32
        } else {
            0
        };
        let (fr, fg, fb) = (
            ((fg_rgb >> 16) & 255) as f32,
            ((fg_rgb >> 8) & 255) as f32,
            (fg_rgb & 255) as f32,
        );
        for y in 0..h {
            let sy = y - dy;
            if !(0..h).contains(&sy) {
                continue;
            }
            for x in 0..w {
                if matches!(role, Role::Toggle)
                    && ((x - ox) as f32) > fw as f32 - 7.5 * s
                    && ((y - oy) as f32) < 7.5 * s
                {
                    continue;
                }
                let a = (fg_alpha[(sy * w + x) as usize] as f32 / 255.0) * fg_scale;
                if a > 0.01 {
                    let dst = &mut pixels[(y * w + x) as usize];
                    dst[0] = (dst[0] as f32 * (1.0 - a) + fb * a).round() as u8;
                    dst[1] = (dst[1] as f32 * (1.0 - a) + fg * a).round() as u8;
                    dst[2] = (dst[2] as f32 * (1.0 - a) + fr * a).round() as u8;
                }
            }
        }
    }

    let ok = BitBlt(
        item.hDC,
        item.rcItem.left,
        item.rcItem.top,
        w,
        h,
        Some(dc),
        0,
        0,
        SRCCOPY,
    )
    .is_ok();
    let _ = SelectObject(dc, old);
    let _ = DeleteObject(HGDIOBJ(dib.0));
    let _ = DeleteDC(dc);
    ok
}
