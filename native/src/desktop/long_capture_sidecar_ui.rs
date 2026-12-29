//! Non-activating top `44 DIP` pure-icon toolbar, live 2D coverage minimap renderer,
//! and bottom `28 DIP` pure numeric telemetry strip for the `Ctrl+3` sidecar HUD.
use super::icons::{draw_icon, SidecarIcon};
use super::*;
use crate::desktop::modal_shell::aa;
use otter_core::wave3_prefs::{LongCaptureMode, PanoramicCropMode};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP,
    TTS_NOPREFIX, TTTOOLINFOW,
};

pub(in crate::desktop::capture_input::long_capture_dialog) const ID_SC_1D: i32 = 120;
pub(in crate::desktop::capture_input::long_capture_dialog) const ID_SC_2D: i32 = 121;
pub(in crate::desktop::capture_input::long_capture_dialog) const ID_SC_STICKY: i32 = 122;
pub(in crate::desktop::capture_input::long_capture_dialog) const ID_SC_CROP: i32 = 123;
pub(in crate::desktop::capture_input::long_capture_dialog) const SIDECAR_BTNS: [i32; 6] =
    [ID_SC_1D, ID_SC_2D, ID_SC_STICKY, ID_SC_CROP, 1, 2];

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

unsafe fn paint_button(
    item: &DRAWITEMSTRUCT,
    face: Face,
    icon: SidecarIcon,
    disabled: bool,
) -> bool {
    let flags = item.itemState.0;
    let state = if disabled || flags & ODS_DISABLED.0 != 0 {
        Interaction::Disabled
    } else if flags & ODS_SELECTED.0 != 0 {
        Interaction::Pressed
    } else if flags & ODS_HOTLIGHT.0 != 0
        || !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid()
    {
        Interaction::Hover
    } else {
        Interaction::Idle
    };
    let theme = theme(item.hwndItem);
    let style = theme.style(face, state, false);
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(item.hwndItem).max(96);
    aa::fill(item.hDC, item.rcItem, theme.colors().panel);
    let rect = aa::inset(item.rcItem, px(1, dpi));
    aa::rounded(item.hDC, rect, px(5, dpi), style.fill, style.edge);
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
    for id in [ID_SC_1D, ID_SC_2D, ID_SC_STICKY, ID_SC_CROP] {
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
        let prefs = input.recording.panoramic_prefs();
        for (id, key) in [
            (ID_SC_1D, "long-capture-mode-1d"),
            (ID_SC_2D, "long-capture-mode-2d"),
            (ID_SC_STICKY, "long-capture-sticky-filter"),
            (ID_SC_CROP, crop_tooltip_key(prefs.crop_mode)),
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

pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn refresh_crop_tooltip(
    hwnd: HWND,
    mode: PanoramicCropMode,
) {
    let tip = HWND(GetPropW(hwnd, w!("Otter.LongCapture.Tip")).0);
    if tip.is_invalid() {
        return;
    }
    if let Ok(ctl) = GetDlgItem(Some(hwnd), ID_SC_CROP) {
        let mut wide: Vec<u16> = crate::ui_text::text(crop_tooltip_key(mode))
            .encode_utf16()
            .chain([0])
            .collect();
        let info = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND,
            hwnd,
            uId: ctl.0 as usize,
            lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
            ..Default::default()
        };
        SendMessageW(
            tip,
            TTM_UPDATETIPTEXTW,
            Some(WPARAM(0)),
            Some(LPARAM(&info as *const _ as isize)),
        );
    }
}

/// Compute top-toolbar button rectangles inside the `240 x header` strip.
pub(in crate::desktop::capture_input::long_capture_dialog) fn toolbar_rects(
    width: i32,
    header: i32,
    dpi: u32,
) -> [(i32, RECT); 6] {
    let sc = |v: i32| (i64::from(v) * i64::from(dpi) / 96) as i32;
    let bw = sc(28).max(20);
    let bh = sc(28).min((header - 6).max(16)).max(16);
    let y = (header - bh) / 2;
    let gap = sc(4).max(2);
    let x0 = sc(8);
    let mk = |idx: i32, x: i32| {
        (
            idx,
            RECT {
                left: x,
                top: y,
                right: x + bw,
                bottom: y + bh,
            },
        )
    };
    let cancel_x = (width - sc(8) - bw).max(x0);
    let finish_x = (cancel_x - gap - bw).max(x0);
    [
        mk(ID_SC_1D, x0),
        mk(ID_SC_2D, x0 + bw + gap),
        mk(ID_SC_STICKY, x0 + (bw + gap) * 2),
        mk(ID_SC_CROP, x0 + (bw + gap) * 3),
        mk(1, finish_x),
        mk(2, cancel_x),
    ]
}

pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn handle_command(
    hwnd: HWND,
    input: &Input,
    cmd: usize,
) -> bool {
    if !input.recording.has_panoramic() {
        return false;
    }
    let mut prefs = input.recording.panoramic_prefs();
    if input.finish.pending() || input.recording.finalized() {
        return true;
    }
    match cmd as i32 {
        ID_SC_1D => prefs.last_mode = LongCaptureMode::Auto1D,
        ID_SC_2D => prefs.last_mode = LongCaptureMode::Panoramic2D,
        ID_SC_STICKY => prefs.sticky_filter = !prefs.sticky_filter,
        ID_SC_CROP => {
            if prefs.last_mode == LongCaptureMode::Panoramic2D {
                prefs.crop_mode = prefs.crop_mode.next();
            } else {
                return true;
            }
        }
        _ => return false,
    };
    input.recording.nav.pin(hwnd);
    if prefs != input.recording.panoramic_prefs() {
        input.recording.set_panoramic_prefs(prefs);
        refresh_crop_tooltip(hwnd, prefs.crop_mode);
        super::super::controls(hwnd, input, input.job.borrow().is_pending());
        recording::drive(hwnd, input);
        for id in SIDECAR_BTNS {
            if let Ok(ctl) = GetDlgItem(Some(hwnd), id) {
                let _ = InvalidateRect(Some(ctl), None, false);
            }
        }
        super::refresh(hwnd);
    }
    true
}

pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn draw_button(
    item: &DRAWITEMSTRUCT,
    input: &Input,
) -> bool {
    let id = item.CtlID as i32;
    if !SIDECAR_BTNS.contains(&id) {
        return false;
    }
    let prefs = input.recording.panoramic_prefs();
    let disabled = id == ID_SC_CROP && prefs.last_mode != LongCaptureMode::Panoramic2D;
    let (icon, active, primary) = match id {
        ID_SC_1D => (
            SidecarIcon::Mode1D,
            prefs.last_mode == LongCaptureMode::Auto1D,
            false,
        ),
        ID_SC_2D => (
            SidecarIcon::Mode2D,
            prefs.last_mode == LongCaptureMode::Panoramic2D,
            false,
        ),
        ID_SC_STICKY => (SidecarIcon::Sticky, prefs.sticky_filter, false),
        ID_SC_CROP => (crop_icon(prefs.crop_mode), false, false),
        1 => (SidecarIcon::FinishCheck, true, true),
        _ => (SidecarIcon::CancelX, false, false),
    };
    let face = if primary {
        Face::Primary
    } else if active {
        Face::Segment { selected: true }
    } else {
        Face::Secondary
    };
    paint_button(item, face, icon, disabled);
    true
}

pub(super) unsafe fn add_toolbar_region(
    hwnd: HWND,
    combined: HRGN,
    strip: RECT,
    dpi: u32,
    reposition: bool,
) -> Result<()> {
    // The mode and finish groups stay attached to the zoom rail, not the growing image.
    for (tid, mut tr) in toolbar_rects(strip.right - strip.left, strip.top, dpi) {
        tr.left += strip.left;
        tr.right += strip.left;
        let part = OwnedRegion(CreateRectRgn(tr.left, tr.top, tr.right, tr.bottom));
        if part.0.is_invalid()
            || CombineRgn(Some(combined), Some(combined), Some(part.0), RGN_OR) == RGN_ERROR
        {
            return Err(Error::from_win32());
        }
        if reposition {
            let ctl = GetDlgItem(Some(hwnd), tid)?;
            SetWindowPos(
                ctl,
                None,
                tr.left,
                tr.top,
                tr.right - tr.left,
                tr.bottom - tr.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
        }
    }
    Ok(())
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

#[cfg(test)]
#[path = "long_capture_panoramic_ui_tests.rs"]
mod panoramic_ui_tests;
#[cfg(test)]
#[path = "long_capture_sidecar_samples.rs"]
pub(in crate::desktop::capture_input::long_capture_dialog) mod samples;
