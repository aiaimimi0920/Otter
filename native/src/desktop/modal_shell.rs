//! Window-scoped Graphite chrome and the original legacy shell for secondary dialogs.
//! Applies right-angle borderless chrome, atomic offscreen surface/tab presentation, and owner-draw button locks.
use crate::desktop::dialog_controls;
use windows::{
    core::{Result, BOOL},
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{
                DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR,
                DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
            },
            Gdi::*,
        },
        UI::{
            Controls::{DRAWITEMSTRUCT, ODT_COMBOBOX},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::IsWindowEnabled,
            WindowsAndMessaging::*,
        },
    },
};

#[path = "modal_aa.rs"]
pub(in crate::desktop) mod aa;
#[path = "modal_shell_controls.rs"]
pub(in crate::desktop) mod controls;
#[path = "modal_field.rs"]
pub(in crate::desktop) mod field;
#[path = "modal_present.rs"]
mod present;
pub(in crate::desktop) use present::{present_atomic, set_child_visible_quiet};
#[path = "modal_segments.rs"]
pub(in crate::desktop) mod segments;

pub(in crate::desktop) use crate::desktop::strip_theme::modeless::install_live;
// Profile-bound dialogs store a small value, never a borrowed Form pointer:
// a nested dialog can pump paints for unrelated owners on the same thread.
use neuro_mini_ui::theme::{Graphite, Preference};
const PROFILE_THEME: windows::core::PCWSTR = windows::core::w!("Otter.Profile.Graphite");
const DARK: usize = 1;
const LIGHT: usize = 2;
const SYSTEM: usize = 4;
const LIVE: usize = 8;
pub(in crate::desktop) unsafe fn bind_live(hwnd: HWND) -> Result<()> {
    SetPropW(hwnd, PROFILE_THEME, Some(HANDLE(LIVE as _)))
}
pub(in crate::desktop) unsafe fn bind_profile(hwnd: HWND, mode: Preference) -> Result<()> {
    let light = crate::desktop::preferences_dialog::graphite::resolve(mode) == Graphite::Light;
    let value = if light { LIGHT } else { DARK }
        | if mode == Preference::System {
            SYSTEM
        } else {
            0
        };
    SetPropW(hwnd, PROFILE_THEME, Some(HANDLE(value as _)))
}
pub(in crate::desktop) unsafe fn unbind_profile(hwnd: HWND) {
    let _ = RemovePropW(hwnd, PROFILE_THEME);
}
pub(in crate::desktop) unsafe fn inherit_export(hwnd: HWND) -> Result<()> {
    let Ok(owner) = GetWindow(hwnd, GW_OWNER) else {
        return Ok(());
    };
    let value = GetPropW(owner, PROFILE_THEME);
    if !value.is_invalid() {
        SetPropW(hwnd, PROFILE_THEME, Some(value))?;
    }
    Ok(())
}
pub(in crate::desktop) unsafe fn theme(hwnd: HWND) -> Option<Graphite> {
    let root = GetAncestor(hwnd, GA_ROOT);
    if root.is_invalid() {
        return None;
    }
    match (GetPropW(root, PROFILE_THEME).0 as usize) & !SYSTEM {
        LIGHT => Some(Graphite::Light),
        DARK => Some(Graphite::Dark),
        LIVE => Some(crate::desktop::strip_theme::current()),
        _ => None,
    }
}
pub(in crate::desktop) const TITLE_ID: u16 = 350;
pub(in crate::desktop) const CLOSE_ID: u16 = 359;

pub(in crate::desktop) fn bg_modal() -> u32 {
    0x12161D
}
pub(in crate::desktop) fn bg_field() -> u32 {
    0x1D232D
}
pub(in crate::desktop) fn text_main() -> u32 {
    neuro_mini_ui::Palette::default().text
}
pub(in crate::desktop) fn text_muted() -> u32 {
    0x8E98A8
}
pub(in crate::desktop) fn accent() -> u32 {
    neuro_mini_ui::Palette::default().signal
}

pub(in crate::desktop) const BG_HEADER: u32 = 0x12161D;
pub(in crate::desktop) const BG_FOOTER: u32 = 0x0E1218;
pub(in crate::desktop) const BG_CARD: u32 = 0x191E27;
pub(in crate::desktop) const BORDER_OUTER: u32 = 0x282D37;
pub(in crate::desktop) const BORDER_CARD: u32 = 0x262C36;
pub(in crate::desktop) const BORDER_FIELD: u32 = 0x2D3440;
const WM_MODAL_FIELD_BACKDROP: u32 = WM_APP + 0x724;

pub(in crate::desktop) fn bgr(rgb: u32) -> COLORREF {
    dialog_controls::color(rgb)
}

pub(in crate::desktop) fn px(hwnd: HWND, dip: i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    (dip * dpi + 48) / 96
}

/// Apply right-angle DWM corner preference, immersive dark titlebar, and dark outer border/caption attributes.
pub(in crate::desktop) unsafe fn apply_dark_frame(hwnd: HWND) {
    let _ = SetWindowRgn(hwnd, None, false);
    refresh_frame(hwnd);
}

/// Recolor without discarding a custom hit-test/clip region set after installation.
pub(in crate::desktop) unsafe fn refresh_frame(hwnd: HWND) {
    let t = theme(hwnd);
    let dark: BOOL = (t != Some(Graphite::Light)).into();
    let corner = DWMWCP_DONOTROUND.0 as u32;
    let border = bgr(t.map_or(BORDER_OUTER, |t| t.colors().edge)).0;
    let caption = bgr(t.map_or(BG_HEADER, |t| t.colors().panel)).0;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        (&dark as *const BOOL).cast(),
        std::mem::size_of::<BOOL>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&corner as *const u32).cast(),
        std::mem::size_of::<u32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        (&border as *const u32).cast(),
        std::mem::size_of::<u32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_CAPTION_COLOR,
        (&caption as *const u32).cast(),
        std::mem::size_of::<u32>() as u32,
    );
}

/// Enable crisp right-angle DWM frame, dark window attributes, dark edit/combo subclasses, and locked owner-draw buttons.
pub(in crate::desktop) unsafe fn install(
    hwnd: HWND,
    edits: &[i32],
    combos: &[i32],
    buttons: &[i32],
) -> Result<()> {
    apply_dark_frame(hwnd);
    dialog_controls::skin::install(hwnd, combos)?;
    for &id in edits {
        if let Ok(ctl) = GetDlgItem(Some(hwnd), id) {
            field::install(ctl)?;
        }
    }
    for &id in buttons.iter().chain([CLOSE_ID as i32].iter()) {
        if let Ok(ctl) = GetDlgItem(Some(hwnd), id) {
            let _ = dialog_controls::button(ctl);
            present::lock_ownerdraw_button(ctl);
        }
    }
    Ok(())
}

/// Paint modal surface, optional DLU-defined card groups, and footer band into an offscreen batch.
pub(in crate::desktop) unsafe fn paint_surface(
    hwnd: HWND,
    dc: HDC,
    cards_dlu: &[[i32; 4]],
    footer_dlu_y: Option<i32>,
) {
    paint_surface_with_dividers(hwnd, dc, cards_dlu, &[], footer_dlu_y);
}

/// Paint modal surface, card groups, section dividers, segment tracks, and right-angle outer border in one buffered pass.
pub(in crate::desktop) unsafe fn paint_surface_with_dividers(
    hwnd: HWND,
    dc: HDC,
    cards_dlu: &[[i32; 4]],
    dividers_dlu: &[[i32; 3]],
    footer_dlu_y: Option<i32>,
) {
    paint_surface_with_footer(
        hwnd,
        dc,
        cards_dlu,
        dividers_dlu,
        footer_dlu_y,
        (BG_FOOTER, BORDER_CARD),
    );
}

pub(in crate::desktop) unsafe fn paint_surface_with_footer(
    hwnd: HWND,
    dc: HDC,
    cards_dlu: &[[i32; 4]],
    dividers_dlu: &[[i32; 3]],
    footer_dlu_y: Option<i32>,
    (footer_bg, footer_line): (u32, u32),
) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    let c = theme(hwnd).map(|t| t.colors());
    let (card, line) = c.map_or((BG_CARD, BORDER_CARD), |c| (c.panel, c.line));
    let (footer_bg, footer_line) = c.map_or((footer_bg, footer_line), |c| (c.panel, c.line));
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        aa::fill(mem, rc, c.map_or_else(bg_modal, |c| c.background));
        if GetDlgItem(Some(hwnd), TITLE_ID as i32).is_ok() {
            let mut hdr = RECT {
                left: 0,
                top: 0,
                right: 4,
                bottom: 24,
            };
            let hdr_bottom = if MapDialogRect(hwnd, &mut hdr).is_ok() && hdr.bottom > 0 {
                hdr.bottom
            } else {
                px(hwnd, 44)
            };
            aa::fill(
                mem,
                RECT {
                    bottom: hdr_bottom,
                    ..rc
                },
                c.map_or(BG_HEADER, |c| c.panel),
            );
            aa::fill(
                mem,
                RECT {
                    top: hdr_bottom - 1,
                    bottom: hdr_bottom,
                    ..rc
                },
                c.map_or(BORDER_CARD, |c| c.line),
            );
        }

        if let Some(fy) = footer_dlu_y {
            let mut m = RECT {
                left: 0,
                top: fy,
                right: 10,
                bottom: fy + 1,
            };
            let _ = MapDialogRect(hwnd, &mut m);
            let footer = RECT {
                left: rc.left,
                top: m.top,
                right: rc.right,
                bottom: rc.bottom,
            };
            aa::fill(mem, footer, footer_bg);
            let line = RECT {
                bottom: m.top + 1,
                ..footer
            };
            aa::fill(mem, line, footer_line);
        }

        for &[x, y, w, h] in cards_dlu {
            if w <= 0 || h <= 0 {
                continue;
            }
            let mut c = RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            if MapDialogRect(hwnd, &mut c).is_ok() {
                aa::rounded(mem, c, px(hwnd, 6), card, line);
            }
        }
        paint_dividers(hwnd, mem, dividers_dlu);
        segments::paint(hwnd, mem);

        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let old = SetDCBrushColor(mem, bgr(c.map_or(BORDER_OUTER, |c| c.edge)));
        FrameRect(mem, &rc, brush);
        SetDCBrushColor(mem, old);
        Ok(())
    });
}

/// Draw crisp 1px horizontal section dividers `[x, y, w]` (in DLUs) inside modal cards.
pub(in crate::desktop) unsafe fn paint_dividers(hwnd: HWND, dc: HDC, lines_dlu: &[[i32; 3]]) {
    for &[x, y, w] in lines_dlu {
        let mut r = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + 1,
        };
        if w > 0 && MapDialogRect(hwnd, &mut r).is_ok() {
            aa::fill(
                dc,
                RECT {
                    bottom: r.top + 1,
                    ..r
                },
                theme(hwnd).map_or(BORDER_CARD, |t| t.colors().line),
            );
        }
    }
}

/// Shared message handler for header drag, close button, dark control colors, and surface erase.
pub(in crate::desktop) unsafe fn handle_chrome(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    cards_dlu: &[[i32; 4]],
    footer_dlu_y: Option<i32>,
) -> Option<isize> {
    if msg == WM_NCDESTROY {
        unbind_profile(hwnd);
    } else if matches!(msg, WM_SETTINGCHANGE | WM_THEMECHANGED)
        && GetPropW(hwnd, PROFILE_THEME).0 as usize & SYSTEM != 0
    {
        if bind_profile(hwnd, Preference::System).is_ok() {
            refresh_frame(hwnd);
            let _ = RedrawWindow(
                Some(hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }
    }
    if msg == WM_ERASEBKGND && wp.0 != 0 {
        paint_surface(hwnd, HDC(wp.0 as *mut _), cards_dlu, footer_dlu_y);
        return Some(1);
    }
    if msg == WM_MODAL_FIELD_BACKDROP {
        let child = HWND(wp.0 as _);
        return Some(
            (if child_inside_card(hwnd, child, cards_dlu) {
                BG_CARD
            } else {
                bg_modal()
            }) as isize
                + 1,
        );
    }
    if msg == WM_NCHITTEST {
        let pt = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        if let Ok(close) = GetDlgItem(Some(hwnd), CLOSE_ID as i32) {
            let mut cr = RECT::default();
            if GetWindowRect(close, &mut cr).is_ok() && PtInRect(&cr, pt).as_bool() {
                return None;
            }
        }
        if let Ok(title) = GetDlgItem(Some(hwnd), TITLE_ID as i32) {
            let mut tr = RECT::default();
            if GetWindowRect(title, &mut tr).is_ok() && PtInRect(&tr, pt).as_bool() {
                SetWindowLongPtrW(
                    hwnd,
                    WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32),
                    HTCAPTION as isize,
                );
                return Some(1);
            }
        }
    }
    if msg == WM_COMMAND && (wp.0 & 0xffff) == CLOSE_ID as usize {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        return Some(1);
    }
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        if wp.0 == TITLE_ID as usize {
            controls::draw_header(hwnd, item);
            return Some(1);
        }
        if wp.0 == CLOSE_ID as usize {
            controls::draw_close(item);
            return Some(1);
        }
        if item.CtlType == ODT_COMBOBOX {
            return dialog_controls::skin::message(hwnd, msg, wp, lp);
        }
    }
    if matches!(
        msg,
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN
    ) {
        let dc = HDC(wp.0 as *mut _);
        let child = HWND(lp.0 as *mut _);
        let mut class = [0u16; 16];
        let len = if !child.is_invalid() {
            GetClassNameW(child, &mut class) as usize
        } else {
            0
        };
        let cls = String::from_utf16_lossy(&class[..len]);
        let is_edit = msg == WM_CTLCOLOREDIT || cls.eq_ignore_ascii_case("Edit");
        let colors = theme(hwnd).map(|t| t.colors());
        let header_label = colors.is_some()
            && msg == WM_CTLCOLORSTATIC
            && GetDlgItem(Some(hwnd), TITLE_ID as i32).is_ok()
            && child_inside_card(hwnd, child, &[[0, 0, 4096, 24]]);
        let in_card = !is_edit
            && !child.is_invalid()
            && (header_label || child_inside_card(hwnd, child, cards_dlu));
        let bg = bgr(if let Some(c) = colors {
            if is_edit {
                field::background(child)
            } else if in_card || footer_dlu_y.is_some_and(|fy| child_in_footer(hwnd, child, fy)) {
                c.panel
            } else {
                c.background
            }
        } else if field::installed(child) {
            field::background(child)
        } else if is_edit {
            bg_field()
        } else if in_card {
            BG_CARD
        } else if footer_dlu_y.is_some_and(|fy| child_in_footer(hwnd, child, fy)) {
            BG_FOOTER
        } else {
            bg_modal()
        });
        let muted = !child.is_invalid() && !IsWindowEnabled(child).as_bool();
        let _ = SetTextColor(
            dc,
            bgr(if let Some(c) = colors {
                if muted {
                    c.muted
                } else if field::terminal(child) {
                    c.accent
                } else {
                    c.text
                }
            } else if muted {
                text_muted()
            } else if field::terminal(child) {
                accent()
            } else {
                text_main()
            }),
        );
        let _ = SetBkColor(dc, bg);
        let _ = SetBkMode(dc, if is_edit { OPAQUE } else { TRANSPARENT });
        SetDCBrushColor(dc, bg);
        return Some(GetStockObject(DC_BRUSH).0 as isize);
    }
    None
}

unsafe fn child_rect(parent: HWND, child: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    GetWindowRect(child, &mut r).ok()?;
    let _ = MapWindowPoints(
        None,
        Some(parent),
        std::slice::from_raw_parts_mut((&mut r as *mut RECT).cast::<POINT>(), 2),
    );
    Some(r)
}

unsafe fn child_inside_card(hwnd: HWND, child: HWND, cards_dlu: &[[i32; 4]]) -> bool {
    let mut wrc = RECT::default();
    if GetWindowRect(child, &mut wrc).is_err() {
        return false;
    }
    let mut pt = POINT {
        x: (wrc.left + wrc.right) / 2,
        y: (wrc.top + wrc.bottom) / 2,
    };
    let _ = ScreenToClient(hwnd, &mut pt);
    cards_dlu.iter().any(|&[x, y, w, h]| {
        let mut c = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        MapDialogRect(hwnd, &mut c).is_ok() && PtInRect(&c, pt).as_bool()
    })
}

unsafe fn child_in_footer(hwnd: HWND, child: HWND, footer_dlu_y: i32) -> bool {
    if child.is_invalid() {
        return false;
    }
    let mut wrc = RECT::default();
    if GetWindowRect(child, &mut wrc).is_err() {
        return false;
    }
    let mut pt = POINT {
        x: wrc.left,
        y: (wrc.top + wrc.bottom) / 2,
    };
    let _ = ScreenToClient(hwnd, &mut pt);
    let mut m = RECT {
        left: 0,
        top: footer_dlu_y,
        right: 4,
        bottom: footer_dlu_y + 1,
    };
    MapDialogRect(hwnd, &mut m).is_ok() && pt.y >= m.top
}
