//! Studio side rail: camera switches, backdrop presets, aspect and sliders.
use super::*;
use crate::desktop::modal_shell::{self, aa, controls::Style};
use otter_core::{record_video_beautify::VideoBeautifyConfig, wave3_prefs::VideoAspectRatio};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

pub(super) const ID_B_ENABLE: u16 = 70;
pub(super) const PIP_LABEL: u16 = 98;
pub(super) const PIP_VALUE: u16 = 99;
pub(super) const ID_PIP_SIZE: u16 = 100;
pub(super) const ID_PIP_RESET: u16 = 101;
pub(super) const ID_PIP_SHRINK: u16 = 96;
pub(super) const ID_B_SMOOTH_CURSOR: u16 = 71;
pub(super) const ID_B_PRESET_BASE: u16 = 72; // 72..=77
pub(super) const ID_B_AR_BASE: u16 = 78; // 78..=82
pub(super) const ID_B_RAD: u16 = 83;
pub(super) const ID_B_PAD: u16 = 84;
pub(super) const ID_B_SHD: u16 = 85;

pub(super) const PAD_VALUE: u16 = 86;
pub(super) const RAD_VALUE: u16 = 87;
pub(super) const SHD_VALUE: u16 = 88;

pub(super) fn beautify_buttons() -> [i32; 15] {
    [
        ID_PIP_RESET,
        ID_PIP_SHRINK,
        ID_B_ENABLE,
        ID_B_SMOOTH_CURSOR,
        72,
        73,
        74,
        75,
        76,
        77,
        78,
        79,
        80,
        81,
        82,
    ]
    .map(i32::from)
}

pub(super) unsafe fn install_sliders(h: HWND, s: &State) -> Result<()> {
    let cfg = s.beautify.get();
    let mut controls = Vec::with_capacity(4);
    controls.push(
        crate::desktop::modal_slider::RangeSlider::create_dlu(
            h,
            [491, 78, 71, 12],
            i32::from(ID_PIP_SIZE),
            50,
            200,
            i32::from(s.pip_edit.get().size_percent),
            modal_shell::BG_CARD,
        )?
        .with_accent_thumb(),
    );
    for (id, y, max, value) in [
        (ID_B_PAD, 166, 64, i32::from(cfg.padding)),
        (ID_B_RAD, 179, 28, i32::from(cfg.corner_radius)),
        (ID_B_SHD, 192, 100, i32::from(cfg.shadow)),
    ] {
        controls.push(
            crate::desktop::modal_slider::RangeSlider::create_dlu(
                h,
                [484, y, 124, 12],
                i32::from(id),
                0,
                max,
                value,
                modal_shell::BG_CARD,
            )?
            .with_accent_thumb(),
        );
    }
    *s.sliders.borrow_mut() = controls;
    Ok(())
}

pub(super) unsafe fn slider_change(h: HWND, s: &State, id: u16, notify: u32, lp: LPARAM) -> bool {
    if notify != u32::from(crate::desktop::modal_slider::SLIDER_CHANGED) || lp.0 == 0 {
        return false;
    }
    let Ok(child) = GetDlgItem(Some(h), i32::from(id)) else {
        return false;
    };
    if child.0 as isize != lp.0 {
        return false;
    }
    let controls = s.sliders.borrow();
    let Some(control) = controls.iter().find(|c| c.hwnd() == child) else {
        return false;
    };
    let mut cfg = s.beautify.get();
    match id {
        ID_PIP_SIZE if s.preview.has_webcam() => {
            let size_percent = control.value() as u16;
            drop(controls);
            player::stop_play(h, s);
            s.pip_edit.set(PipEdit {
                size_percent,
                ..s.pip_edit.get()
            });
            return true;
        }
        ID_B_PAD => cfg.padding = control.value() as u16,
        ID_B_RAD => cfg.corner_radius = control.value() as u16,
        ID_B_SHD => cfg.shadow = control.value() as u8,
        _ => return false,
    }
    cfg.enabled = true;
    s.beautify.set(cfg);
    true
}

pub(super) fn handle_command(s: &State, id: u16) -> bool {
    let mut cfg = s.beautify.get();
    match id {
        ID_PIP_RESET => s.pip_edit.set(PipEdit::default()),
        ID_PIP_SHRINK => s.pip_shrink.set(!s.pip_shrink.get()),
        ID_B_ENABLE => cfg.enabled = !cfg.enabled,
        ID_B_SMOOTH_CURSOR => cfg.smooth_cursor = !cfg.smooth_cursor,
        72..=77 => {
            cfg.preset = (id - ID_B_PRESET_BASE) as u8;
            cfg.enabled = true;
        }
        78..=82 => {
            cfg.aspect_ratio = VideoAspectRatio::ALL[(id - ID_B_AR_BASE) as usize];
            cfg.enabled = true;
        }
        _ => return false,
    }
    s.beautify.set(cfg);
    true
}

pub(super) unsafe fn update_labels(h: HWND, s: &State) {
    let cfg = s.beautify.get();
    let _ = SetDlgItemTextW(
        h,
        i32::from(RAD_VALUE),
        &HSTRING::from(cfg.corner_radius.to_string()),
    );
    let _ = SetDlgItemTextW(
        h,
        i32::from(PAD_VALUE),
        &HSTRING::from(cfg.padding.to_string()),
    );
    let _ = SetDlgItemTextW(
        h,
        i32::from(SHD_VALUE),
        &HSTRING::from(format!("{}%", cfg.shadow)),
    );
    let pip = s.pip_edit.get();
    let has_camera = s.preview.has_webcam();
    if let Ok(slider) = GetDlgItem(Some(h), i32::from(ID_PIP_SIZE)) {
        if let Some(ctrl) = s.sliders.borrow().iter().find(|c| c.hwnd() == slider) {
            ctrl.set_value(i32::from(pip.size_percent));
        }
    }
    let _ = SetDlgItemTextW(
        h,
        i32::from(PIP_VALUE),
        &HSTRING::from(format!("{}%", pip.size_percent)),
    );
    for (id, enabled) in [
        (ID_PIP_SIZE, has_camera),
        (ID_PIP_RESET, has_camera && pip != PipEdit::default()),
        (ID_PIP_SHRINK, has_camera),
        (
            ID_B_SMOOTH_CURSOR,
            s.preview.cursor_hidden && s.preview.pointer_log.is_some(),
        ),
    ] {
        if let Ok(sc) = GetDlgItem(Some(h), i32::from(id)) {
            let _ = EnableWindow(sc, enabled);
        }
    }
    for id in beautify_buttons() {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            let _ = InvalidateRect(Some(ctl), None, false);
        }
    }
}

pub(super) unsafe fn draw_swatch(h: HWND, item: &DRAWITEMSTRUCT, s: &State, id: u16) -> bool {
    if !(72..=77).contains(&id) {
        return false;
    }
    let idx = (id - ID_B_PRESET_BASE) as usize;
    let (first, last) = VideoBeautifyConfig::preset_gradient(idx as u8);
    let colors = [first, last].map(|[r, g, b]| u32::from_be_bytes([0, r, g, b]));
    let cfg = s.beautify.get();
    let active = cfg.enabled && usize::from(cfg.preset) == idx;
    let hot = item.itemState.0 & 0x10 != 0
        || !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid();
    let c = crate::desktop::strip_theme::current().colors();
    aa::fill(item.hDC, item.rcItem, c.panel);
    // Separate the selection ring from the actual gradient, including dark swatches on white.
    let radius = modal_shell::px(h, 5);
    let face = if active {
        let rim = modal_shell::px(h, 2);
        aa::rounded(item.hDC, item.rcItem, radius + rim, c.accent, c.accent);
        aa::rounded(
            item.hDC,
            aa::inset(item.rcItem, rim),
            radius,
            c.panel,
            c.panel,
        );
        aa::inset(item.rcItem, rim + modal_shell::px(h, 1))
    } else {
        aa::inset(item.rcItem, 1)
    };
    aa::gradient_tile(
        item.hDC,
        face,
        radius,
        colors,
        if hot && !active { c.dim } else { c.edge },
    );
    true
}

pub(super) fn style_for_button(s: &State, id: u16) -> Option<(Style, u32)> {
    let cfg = s.beautify.get();
    match id {
        ID_PIP_RESET => Some((Style::Ghost, modal_shell::BG_CARD)),
        ID_PIP_SHRINK | ID_B_ENABLE | ID_B_SMOOTH_CURSOR => {
            let on = match id {
                ID_PIP_SHRINK => s.preview.has_webcam() && s.pip_shrink.get(),
                ID_B_ENABLE => cfg.enabled,
                _ => {
                    s.preview.cursor_hidden && s.preview.pointer_log.is_some() && cfg.smooth_cursor
                }
            };
            Some((Style::Switch { on }, modal_shell::BG_CARD))
        }
        78..=82 => {
            let ratio = VideoAspectRatio::ALL[(id - ID_B_AR_BASE) as usize];
            Some((
                Style::Segment {
                    active: cfg.enabled && cfg.aspect_ratio == ratio,
                },
                modal_shell::BG_CARD,
            ))
        }
        _ => None,
    }
}
