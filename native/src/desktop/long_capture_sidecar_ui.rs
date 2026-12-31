//! Anchored toolbar: actions are momentary, only the mode and magnet retain state.
use super::icons::{draw_icon, SidecarIcon};
use super::*;
use crate::desktop::modal_shell::aa;
use otter_core::wave3_prefs::PanoramicCropMode;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX,
    TTTOOLINFOW,
};

pub(in crate::desktop::capture_input::long_capture_dialog) const VIEW: i32 = 120;
pub(in crate::desktop::capture_input::long_capture_dialog) const TRIM: i32 = 121;
pub(in crate::desktop::capture_input::long_capture_dialog) const SNAP: i32 = 125;
const PRESETS: [PanoramicCropMode; 3] = [
    PanoramicCropMode::MaxCompleteRect,
    PanoramicCropMode::FullEnvelopeTransparent,
    PanoramicCropMode::FullEnvelopeBackgroundFill,
];
pub(in crate::desktop::capture_input::long_capture_dialog) const SIDECAR_BTNS: [i32; 8] =
    [VIEW, TRIM, 122, 123, 124, SNAP, 1, 2];
pub(super) const FLASH: usize = 0x4f68;

#[path = "long_capture_sidecar_minimap.rs"]
mod sidecar_minimap;
pub(super) use sidecar_minimap::{geometry, hit_rect, paint_content};

use neuro_mini_ui::theme::{Face, Graphite, Interaction};
use windows::Win32::UI::Controls::{ODS_DISABLED, ODS_HOTLIGHT, ODS_SELECTED};

pub(super) unsafe fn theme(hwnd: HWND) -> Graphite {
    crate::desktop::modal_shell::theme(hwnd).unwrap_or(Graphite::Dark)
}

pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn button_background(
    hwnd: HWND,
    wp: WPARAM,
) -> isize {
    let dc = HDC(wp.0 as _);
    SetDCBrushColor(
        dc,
        crate::desktop::modal_shell::bgr(theme(hwnd).colors().panel),
    );
    GetStockObject(DC_BRUSH).0 as isize
}

unsafe fn paint_button(item: &DRAWITEMSTRUCT, face: Face, icon: SidecarIcon, flash: bool) -> bool {
    let state = interaction(item);
    let theme = theme(item.hwndItem);
    let style = theme.style(face, state, false);
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(item.hwndItem).max(96);
    aa::fill(item.hDC, item.rcItem, theme.colors().panel);
    let rect = item.rcItem;
    aa::rounded(
        item.hDC,
        rect,
        px(5, dpi),
        style.fill,
        if flash {
            theme.colors().accent
        } else {
            style.edge
        },
    );
    let pad = if matches!(icon, SidecarIcon::Arrow(_)) {
        2
    } else {
        3
    };
    draw_icon(
        item.hDC,
        aa::inset(rect, px(pad, dpi)),
        icon,
        style.ink,
        style.fill,
    )
}

fn crop_tooltip_key(mode: PanoramicCropMode) -> &'static str {
    match mode {
        PanoramicCropMode::MaxCompleteRect => "long-capture-crop-max-rect",
        PanoramicCropMode::FullEnvelopeTransparent => "long-capture-crop-transparent",
        PanoramicCropMode::FullEnvelopeBackgroundFill => "long-capture-crop-bg-fill",
    }
}

pub(in crate::desktop::capture_input::long_capture_dialog) fn crop_icon(
    mode: PanoramicCropMode,
) -> SidecarIcon {
    match mode {
        PanoramicCropMode::MaxCompleteRect => SidecarIcon::CropMaxRect,
        PanoramicCropMode::FullEnvelopeTransparent => SidecarIcon::CropTransparent,
        PanoramicCropMode::FullEnvelopeBackgroundFill => SidecarIcon::CropBgFill,
    }
}

pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn create_toolbar_buttons(
    hwnd: HWND,
    input: &Input,
) -> Result<Option<HWND>> {
    if !input.recording.has_panoramic() {
        return Ok(None);
    }
    for id in VIEW..=SNAP {
        let button = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_OWNERDRAW as u32),
            0,
            0,
            28,
            28,
            Some(hwnd),
            Some(HMENU(id as isize as *mut _)),
            None,
            None,
        )?;
        neuro_mini_ui::prepare_button(button)?;
        SendMessageW(
            button,
            WM_SETFONT,
            Some(WPARAM(
                SendMessageW(hwnd, WM_GETFONT, None, None).0 as usize,
            )),
            None,
        );
    }
    // Reuse existing Finish (1) and Cancel (2) controls as pure-icon owner-draw buttons.
    for id in [1, 2] {
        if let Ok(ctl) = GetDlgItem(Some(hwnd), id) {
            SetWindowLongPtrW(
                ctl,
                GWL_STYLE,
                (WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_OWNERDRAW as u32)).0 as isize,
            );
            neuro_mini_ui::prepare_button(ctl)?;
            let _ = ShowWindow(ctl, SW_SHOWNOACTIVATE);
        }
    }
    let tip = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        w!("tooltips_class32"),
        None,
        WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
        0,
        0,
        0,
        0,
        Some(hwnd),
        None,
        None,
        None,
    )
    .ok();
    if let Some(tip_h) = tip {
        SetWindowDisplayAffinity(tip_h, WDA_EXCLUDEFROMCAPTURE)?;
        long_capture_source::scroll::mark_overlay(tip_h)?;
        for (id, key) in [
            (VIEW, "long-capture-view-tip"),
            (TRIM, "long-capture-trim-tip"),
            (122, crop_tooltip_key(PRESETS[0])),
            (123, crop_tooltip_key(PRESETS[1])),
            (124, crop_tooltip_key(PRESETS[2])),
            (SNAP, "long-capture-snap-tip"),
            (108, "long-capture-nav-up"),
            (109, "long-capture-nav-left"),
            (110, "long-capture-nav-right"),
            (111, "long-capture-nav-down"),
            (1, "long-capture-finish-tip"),
            (2, "common-cancel"),
        ] {
            if let Ok(ctl) = GetDlgItem(Some(hwnd), id) {
                let mut wide: Vec<u16> = crate::ui_text::text(key)
                    .encode_utf16()
                    .chain([0])
                    .collect();
                let info = TTTOOLINFOW {
                    cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                    uFlags: TTF_IDISHWND | TTF_SUBCLASS,
                    hwnd,
                    uId: ctl.0 as usize,
                    lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
                    ..Default::default()
                };
                SendMessageW(
                    tip_h,
                    TTM_ADDTOOLW,
                    Some(WPARAM(0)),
                    Some(LPARAM(&info as *const _ as isize)),
                );
            }
        }
        SetPropW(hwnd, w!("Otter.LongCapture.Tip"), Some(HANDLE(tip_h.0)))?;
    }
    Ok(tip)
}

unsafe fn interaction(item: &DRAWITEMSTRUCT) -> Interaction {
    let flags = item.itemState.0;
    if flags & ODS_DISABLED.0 != 0 {
        Interaction::Disabled
    } else if flags & ODS_SELECTED.0 != 0 {
        Interaction::Pressed
    } else if flags & ODS_HOTLIGHT.0 != 0
        || !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid()
    {
        Interaction::Hover
    } else {
        Interaction::Idle
    }
}
fn toolbar_rects(strip: RECT, dpi: u32) -> [(i32, RECT); 12] {
    let make = |id, x, y, w, h| {
        let left = strip.left + px(x, dpi);
        let top = px(y, dpi);
        (
            id,
            RECT {
                left,
                top,
                right: left + px(w, dpi),
                bottom: top + px(h, dpi),
            },
        )
    };
    let action = |id, x| make(id, x, 70, 26, 22);
    [
        make(VIEW, 10, 7, 54, 26),
        make(TRIM, 64, 7, 54, 26),
        make(1, 172, 6, 28, 28),
        make(2, 204, 6, 28, 28),
        action(108, 8),
        action(111, 38),
        action(109, 68),
        action(110, 98),
        action(122, 8),
        action(123, 38),
        action(124, 68),
        make(SNAP, 99, 70, 58, 22),
    ]
}
pub(super) unsafe fn layout_buttons(
    hwnd: HWND,
    strip: RECT,
    dpi: u32,
    trimming: bool,
) -> Result<()> {
    for (id, r) in toolbar_rects(strip, dpi) {
        let ctl = GetDlgItem(Some(hwnd), id)?;
        let visible = match id {
            108..=111 => !trimming,
            122..=SNAP => trimming,
            _ => true,
        };
        SetWindowPos(
            ctl,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE
                | SWP_NOZORDER
                | SWP_NOREDRAW
                | if visible {
                    SWP_SHOWWINDOW
                } else {
                    SWP_HIDEWINDOW
                },
        )?;
    }
    Ok(())
}
unsafe fn invalidate(hwnd: HWND, id: i32) {
    if let Ok(ctl) = GetDlgItem(Some(hwnd), id) {
        let _ = InvalidateRect(Some(ctl), None, false);
    }
}
pub(super) unsafe fn clear_flash(hwnd: HWND, input: &Input) {
    let _ = KillTimer(Some(hwnd), FLASH);
    if let Some(id) = input.recording.trim.flash.take() {
        invalidate(hwnd, id);
    }
}
pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn handle_command(
    hwnd: HWND,
    input: &Input,
    cmd: usize,
) -> bool {
    let rec = &input.recording;
    let trim = &rec.trim;
    if !rec.has_panoramic() {
        return false;
    }
    if input.finish.pending()
        || rec.finalized()
        || crate::desktop::capture_input::finish_route::suspended(hwnd)
    {
        return true;
    }
    let mut prefs = rec.panoramic_prefs();
    let id = cmd as i32;
    rec.nav.pin(hwnd);
    match id {
        VIEW | TRIM => {
            if trim.active.get() == (id == TRIM) {
                return true;
            }
            trim.end(false);
            rec.nav.clear();
            clear_flash(hwnd, input);
            trim.active.set(id == TRIM);
            if let Some(mm) = rec.minimap.borrow().as_ref() {
                trim.reindex(mm);
            }
        }
        122..=124 if trim.active.get() => {
            trim.end(false);
            trim.manual.set(Default::default());
            prefs.crop_mode = PRESETS[(id - 122) as usize];
            clear_flash(hwnd, input);
            if SetTimer(Some(hwnd), FLASH, 240, None) != 0 {
                trim.flash.set(Some(id));
            }
            invalidate(hwnd, id);
        }
        SNAP if trim.active.get() => {
            prefs.trim_auto_snap = !prefs.trim_auto_snap;
            invalidate(hwnd, id);
        }
        _ => return false,
    }
    let crop_changed = prefs.crop_mode != rec.panoramic_prefs().crop_mode;
    rec.set_panoramic_prefs(prefs);
    if crop_changed {
        if let Some(mm) = rec.minimap.borrow().as_ref() {
            trim.reindex(mm);
        }
        recording::drive(hwnd, input);
    }
    super::refresh(hwnd);
    true
}
unsafe fn switch(dc: HDC, r: RECT, dpi: u32, theme: Graphite, state: Interaction, on: bool) {
    let colors = theme.colors();
    let style = theme.style(Face::Switch { on }, state, false);
    aa::fill(dc, r, colors.panel);
    let top = (r.top + r.bottom - px(14, dpi)) / 2;
    let rect = |x, w| RECT {
        left: r.left + px(x, dpi),
        top,
        right: r.left + px(x + w, dpi),
        bottom: top + px(14, dpi),
    };
    aa::fill(
        dc,
        RECT {
            right: r.left + 1,
            ..rect(0, 1)
        },
        colors.line,
    );
    draw_icon(
        dc,
        rect(9, 14),
        SidecarIcon::Magnet,
        if on { colors.accent } else { colors.muted },
        colors.panel,
    );
    let track = rect(29, 26);
    aa::rounded(dc, track, px(7, dpi), style.fill, style.edge);
    let knob = aa::inset(rect(if on { 41 } else { 29 }, 14), px(2, dpi));
    aa::rounded(dc, knob, px(5, dpi), style.ink, style.ink);
}
pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn draw_button(
    item: &DRAWITEMSTRUCT,
    input: &Input,
) -> bool {
    let id = item.CtlID as i32;
    if !SIDECAR_BTNS.contains(&id) {
        return false;
    }
    let trim = &input.recording.trim;
    let dc = item.hDC;
    let r = item.rcItem;
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(item.hwndItem).max(96);
    let theme = theme(item.hwndItem);
    let state = interaction(item);
    match id {
        VIEW | TRIM => {
            let selected = (id == TRIM) == trim.active.get();
            let rail = theme.style(Face::SegmentRail, Interaction::Idle, false);
            let style = theme.style(Face::Segment { selected }, state, false);
            aa::fill(dc, r, rail.fill);
            aa::rounded(dc, r, px(5, dpi), style.fill, style.edge);
            let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
            let old = SelectObject(dc, HGDIOBJ(font.0 as _));
            let mut label = tr(if id == VIEW {
                "long-capture-view"
            } else {
                "long-capture-trim"
            })
            .encode_utf16()
            .collect::<Vec<_>>();
            let bg = SetBkMode(dc, TRANSPARENT);
            let ink = SetTextColor(dc, crate::desktop::modal_shell::bgr(style.ink));
            DrawTextW(
                dc,
                &mut label,
                &mut { r },
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            SetTextColor(dc, ink);
            SetBkMode(dc, BACKGROUND_MODE(bg as u32));
            SelectObject(dc, old);
            if id == TRIM && !selected && !trim.manual.get().is_empty() {
                let a = px(3, dpi);
                let x = r.right - px(6, dpi);
                let y = r.top + px(6, dpi);
                aa::rounded(
                    dc,
                    RECT {
                        left: x - a,
                        top: y - a,
                        right: x + a,
                        bottom: y + a,
                    },
                    a,
                    0x2388ff,
                    0x2388ff,
                );
            }
        }
        SNAP => switch(
            dc,
            r,
            dpi,
            theme,
            state,
            input.recording.panoramic_prefs().trim_auto_snap,
        ),
        122..=124 => {
            paint_button(
                item,
                Face::Secondary,
                crop_icon(PRESETS[(id - 122) as usize]),
                trim.flash.get() == Some(id),
            );
        }
        1 => {
            paint_button(item, Face::Primary, SidecarIcon::FinishCheck, false);
        }
        _ => {
            paint_button(item, Face::Secondary, SidecarIcon::CancelX, false);
        }
    }
    true
}

pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn handle_draw_item(
    wp: WPARAM,
    lp: LPARAM,
    input: &Input,
) -> isize {
    let item = &*(lp.0 as *const DRAWITEMSTRUCT);
    if (108..=111).contains(&wp.0) {
        if input.recording.has_panoramic() {
            if !paint_button(item, Face::Secondary, SidecarIcon::Arrow(wp.0), false) {
                let mut face = item.rcItem;
                let colors = theme(item.hwndItem).colors();
                let ink = if item.itemState.0 & ODS_DISABLED.0 != 0 {
                    colors.disabled
                } else {
                    colors.text
                };
                // Preserve the direction even if Direct2D loses its DC target.
                let mut glyph = [0u16; 4];
                let n = GetWindowTextW(item.hwndItem, &mut glyph) as usize;
                let mode = SetBkMode(item.hDC, TRANSPARENT);
                let old = SetTextColor(item.hDC, crate::desktop::modal_shell::bgr(ink));
                DrawTextW(
                    item.hDC,
                    &mut glyph[..n],
                    &mut face,
                    DT_CENTER | DT_SINGLELINE | DT_VCENTER,
                );
                SetTextColor(item.hDC, old);
                SetBkMode(item.hDC, BACKGROUND_MODE(mode as u32));
            }
            return 1;
        }
        crate::desktop::document_window::parameter_panel::theme::button(item);
        return 1;
    }
    if input.recording.has_panoramic() && draw_button(item, input) {
        return 1;
    }
    0
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_panoramic_ui_tests.rs"]
mod panoramic_ui_tests;
#[cfg(test)]
#[path = "long_capture_sidecar_samples.rs"]
pub(in crate::desktop::capture_input::long_capture_dialog) mod samples;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_trim_tests.rs"]
mod trim_tests;
