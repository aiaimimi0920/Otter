//! Preset slot strip and live mini-preview Direct2D painters for `Otter.PrefsBeautifyModal`.
use super::{
    preferences_beautify_modal_layout::{MHit, MLayout},
    preferences_theme::*,
};
use crate::{
    app_settings_document::{
        BeautifyPresets, BeautifySavedTemplate, SavedHeader, SavedRatio, MAX_PADDING, MAX_RADIUS,
    },
    desktop::export::source_resolution::beautify::Settings as BeautifyStyle,
};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::{DT_CENTER, HDC};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetWindowTextW, SendMessageW, SetWindowPos, SetWindowTextW, ES_AUTOHSCROLL,
    ES_CENTER, HMENU, SWP_NOACTIVATE, SWP_NOZORDER, WINDOW_EX_STYLE, WINDOW_STYLE, WM_SETFONT,
    WS_CHILD, WS_TABSTOP, WS_VISIBLE,
};

pub(super) unsafe fn create_edits(
    hwnd: HWND,
    tpl: &BeautifySavedTemplate,
    lay: &MLayout,
    mono: windows::Win32::Graphics::Gdi::HFONT,
) -> [HWND; 3] {
    use super::preferences_beautify_modal_layout::MSlot;
    use windows::core::{w, HSTRING};
    let mut edits = [HWND::default(); 3];
    let vals = [
        tpl.padding.to_string(),
        tpl.radius.to_string(),
        tpl.strength.to_string(),
    ];
    for (i, &(_, _, er)) in lay.edit_boxes.iter().enumerate() {
        let style =
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE((ES_CENTER | ES_AUTOHSCROLL) as u32);
        let Ok(ctl) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            &HSTRING::from(vals[i].as_str()),
            style,
            er.left,
            er.top,
            (er.right - er.left).max(1),
            (er.bottom - er.top).max(1),
            Some(hwnd),
            Some(HMENU(MSlot::ALL[i].id() as usize as _)),
            None,
            None,
        ) else {
            continue;
        };
        SendMessageW(
            ctl,
            WM_SETFONT,
            Some(WPARAM(mono.0 as usize)),
            Some(LPARAM(0)),
        );
        SendMessageW(ctl, 0x00c5, Some(WPARAM(3)), Some(LPARAM(0)));
        edits[i] = ctl;
    }
    edits
}

pub(super) unsafe fn sync_edits(edits: &[HWND; 3], tpl: &BeautifySavedTemplate) {
    use windows::core::HSTRING;
    let vals = [
        tpl.padding.to_string(),
        tpl.radius.to_string(),
        tpl.strength.to_string(),
    ];
    for (ctl, val) in edits.iter().zip(&vals) {
        if !ctl.is_invalid() {
            let _ = SetWindowTextW(*ctl, &HSTRING::from(val.as_str()));
        }
    }
}

pub(super) unsafe fn read_num(edits: &[HWND; 3], idx: usize) -> Option<u32> {
    let mut buf = [0u16; 16];
    let n = GetWindowTextW(edits[idx], &mut buf) as usize;
    String::from_utf16_lossy(&buf[..n]).trim().parse().ok()
}

pub(super) unsafe fn reposition_edits(edits: &[HWND; 3], lay: &MLayout) {
    for (&edit, &(_, _, er)) in edits.iter().zip(&lay.edit_boxes) {
        if !edit.is_invalid() {
            let _ = SetWindowPos(
                edit,
                None,
                er.left,
                er.top,
                er.right - er.left,
                er.bottom - er.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

pub(super) fn apply_preset_hit(
    hit: MHit,
    presets: &mut BeautifyPresets,
    tpl: &mut BeautifySavedTemplate,
    auto_balance: &mut bool,
    custom_prefix: &str,
) -> bool {
    let sync_from_active =
        |presets: &BeautifyPresets, tpl: &mut BeautifySavedTemplate, auto_balance: &mut bool| {
            let slot = presets.active_slot();
            *tpl = slot.template.clone();
            *auto_balance = slot.auto_balance;
        };
    let flush = |presets: &mut BeautifyPresets, tpl: &BeautifySavedTemplate, ab: bool| {
        let slot = presets.active_slot_mut();
        slot.template = tpl.clone();
        slot.auto_balance = ab;
    };
    match hit {
        MHit::Preset(i) if i < presets.slots.len() && i != presets.active => {
            flush(presets, tpl, *auto_balance);
            presets.active = i;
            sync_from_active(presets, tpl, auto_balance);
            true
        }
        MHit::PresetAdd => {
            flush(presets, tpl, *auto_balance);
            let name = format!("{custom_prefix} {}", presets.slots.len() + 1);
            if presets.add_slot_from_active(name).is_some() {
                sync_from_active(presets, tpl, auto_balance);
                true
            } else {
                false
            }
        }
        MHit::PresetDel => {
            let idx = presets.active;
            if presets.remove_slot(idx) {
                sync_from_active(presets, tpl, auto_balance);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) fn rgb_hex(c: [u8; 3]) -> u32 {
    (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2])
}

pub(super) fn backdrop_colors(id: &str, custom: [[u8; 3]; 2]) -> ([u8; 3], [u8; 3]) {
    if id == "custom" {
        (custom[0], custom[1])
    } else if id == "adaptive" {
        ([40, 108, 152], [22, 48, 76])
    } else {
        BeautifyStyle::preset_colors(id)
    }
}

pub(super) unsafe fn paint_gradient_rr(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    rad: f32,
    c0: [u8; 3],
    c1: [u8; 3],
) {
    let _sample = Frame::literal();
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: d2d_color(rgb_hex(c0), 1.0),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: d2d_color(rgb_hex(c1), 1.0),
        },
    ];
    let Ok(sc) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
    else {
        return;
    };
    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: D2D_POINT_2F {
            x: rc.left as f32,
            y: rc.top as f32,
        },
        endPoint: D2D_POINT_2F {
            x: rc.right as f32,
            y: rc.bottom as f32,
        },
    };
    if let Ok(brush) = rt.CreateLinearGradientBrush(&props, None, &sc) {
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(rc),
            radiusX: rad,
            radiusY: rad,
        };
        rt.FillRoundedRectangle(&rr, &brush);
    }
}

pub(super) unsafe fn paint_preset_strip_d2d(
    rt: &ID2D1DCRenderTarget,
    lay: &MLayout,
    presets: &BeautifyPresets,
    hover: Option<MHit>,
    dpi: u32,
) {
    fill_rect(rt, lay.preset_bar, PANEL);
    for (i, _) in presets.slots.iter().enumerate() {
        if let Some(rc) = lay.rect_of(MHit::Preset(i)) {
            let kind = if presets.active == i {
                BtnKind::Choice
            } else {
                BtnKind::Secondary
            };
            draw_button_chrome(rt, rc, kind, hover == Some(MHit::Preset(i)), false, dpi);
        }
    }
    if let Some(rc) = lay.rect_of(MHit::PresetAdd) {
        draw_button_chrome(
            rt,
            rc,
            BtnKind::Secondary,
            hover == Some(MHit::PresetAdd),
            false,
            dpi,
        );
    }
    if let Some(rc) = lay.rect_of(MHit::PresetDel) {
        draw_button_chrome(
            rt,
            rc,
            BtnKind::Secondary,
            hover == Some(MHit::PresetDel),
            false,
            dpi,
        );
        let cx = (rc.left + rc.right) as f32 * 0.5;
        let cy = (rc.top + rc.bottom) as f32 * 0.5;
        let col = if hover == Some(MHit::PresetDel) {
            DANGER
        } else {
            MUTED
        };
        draw_close_x(rt, cx, cy, pxf(dpi, 3.5), col, dpi);
    }
    let y = lay.preset_bar.bottom as f32 - 0.5;
    draw_line(
        rt,
        lay.sheet.left as f32 + 1.0,
        y,
        lay.sheet.right as f32 - 1.0,
        y,
        DIVIDER,
        1.0,
    );
}

pub(super) unsafe fn paint_preset_strip_text(
    mem: HDC,
    fonts: &Fonts,
    lay: &MLayout,
    presets: &BeautifyPresets,
    hover: Option<MHit>,
) {
    for (i, slot) in presets.slots.iter().enumerate() {
        if let Some(rc) = lay.rect_of(MHit::Preset(i)) {
            let col = sheet_ink(presets.active == i, hover == Some(MHit::Preset(i)));
            let label = slot.display_label();
            draw_text(mem, fonts.small, rc, &label, col, DT_CENTER);
        }
    }
    if let Some(rc) = lay.rect_of(MHit::PresetAdd) {
        let col = if hover == Some(MHit::PresetAdd) {
            SIGNAL
        } else {
            MUTED
        };
        draw_text(mem, fonts.bold, rc, "+", col, DT_CENTER);
    }
}

pub(super) unsafe fn paint_preview_d2d(
    rt: &ID2D1DCRenderTarget,
    box_rc: RECT,
    tpl: &BeautifySavedTemplate,
    dpi: u32,
) {
    let avail_w = (box_rc.right - box_rc.left - px(dpi, 36)).max(40) as f32;
    let avail_h = (box_rc.bottom - box_rc.top - px(dpi, 22)).max(40) as f32;
    let aspect = match tpl.ratio {
        SavedRatio::Auto | SavedRatio::Landscape => 16.0 / 9.0,
        SavedRatio::Classic => 4.0 / 3.0,
        SavedRatio::Square => 1.0,
        SavedRatio::Portrait => 9.0 / 16.0,
    };
    let (fw, fh) = if avail_w / avail_h > aspect {
        (avail_h * aspect, avail_h)
    } else {
        (avail_w, avail_w / aspect)
    };
    let fx = (box_rc.left + box_rc.right) as f32 * 0.5 - fw * 0.5;
    let fy = (box_rc.top + box_rc.bottom) as f32 * 0.5 - fh * 0.5;
    let frame = r(fx as i32, fy as i32, (fx + fw) as i32, (fy + fh) as i32);

    if !tpl.enabled {
        fill_stroke_rr(rt, frame, pxf(dpi, 5.0), CONTROL, LINE, pxf(dpi, 1.0));
        return;
    }
    let _sample = Frame::literal();
    if tpl.background == "transparent" {
        fill_rr(rt, frame, pxf(dpi, 5.0), 0x1A2029);
        let cell = px(dpi, 10).max(4);
        let (mut cy, mut row) = (frame.top, 0);
        while cy < frame.bottom {
            let (mut cx, mut col) = (frame.left, row);
            while cx < frame.right {
                if col % 2 == 0 {
                    fill_rect(
                        rt,
                        r(
                            cx,
                            cy,
                            (cx + cell).min(frame.right),
                            (cy + cell).min(frame.bottom),
                        ),
                        0x262E3A,
                    );
                }
                cx += cell;
                col += 1;
            }
            cy += cell;
            row += 1;
        }
    } else {
        let (c0, c1) = backdrop_colors(&tpl.background, tpl.colors);
        paint_gradient_rr(rt, frame, pxf(dpi, 5.0), c0, c1);
    }

    let pad_ratio = (tpl.padding as f32 / MAX_PADDING as f32).clamp(0.0, 1.0);
    let ix = (fw * (0.06 + 0.24 * pad_ratio)) as i32;
    let iy = (fh * (0.08 + 0.24 * pad_ratio)) as i32;
    let card = r(
        (frame.left + ix).min(frame.right - 16),
        (frame.top + iy).min(frame.bottom - 14),
        (frame.right - ix).max(frame.left + 16),
        (frame.bottom - iy).max(frame.top + 14),
    );
    let max_r = (card.bottom - card.top) as f32 * 0.45;
    let rad = ((tpl.radius as f32 / MAX_RADIUS as f32) * pxf(dpi, 12.0)).min(max_r);
    if tpl.strength > 0 {
        let off = px(dpi, 2 + (tpl.strength as i32) / 25);
        let alpha = 0.14 + (tpl.strength as f32 / 100.0) * 0.38;
        if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(0x000000, alpha), None) {
            let sr = r(
                card.left + off / 2,
                card.top + off,
                card.right + off / 2,
                card.bottom + off,
            );
            let rr = D2D1_ROUNDED_RECT {
                rect: d2d_rect(sr),
                radiusX: rad,
                radiusY: rad,
            };
            rt.FillRoundedRectangle(&rr, &b);
        }
    }
    fill_stroke_rr(rt, card, rad, 0x111720, 0x334050, pxf(dpi, 1.0));
    paint_card_header(rt, card, tpl.header, dpi);
}

unsafe fn paint_card_header(rt: &ID2D1DCRenderTarget, card: RECT, header: SavedHeader, dpi: u32) {
    if header == SavedHeader::None {
        return;
    }
    let hh = px(dpi, 13).min((card.bottom - card.top) / 3);
    let hbar = r(card.left + 1, card.top + 1, card.right - 1, card.top + hh);
    fill_rect(rt, hbar, 0x1B2330);
    let cy = (hbar.top + hbar.bottom) as f32 * 0.5;
    if header == SavedHeader::Mac {
        let rd = pxf(dpi, 2.2);
        for (i, hex) in [0xFF5F57u32, 0xFEBC2E, 0x28C840].iter().enumerate() {
            if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(*hex, 1.0), None) {
                let pt = D2D_POINT_2F {
                    x: hbar.left as f32 + pxf(dpi, 7.0 + i as f32 * 7.0),
                    y: cy,
                };
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt,
                        radiusX: rd,
                        radiusY: rd,
                    },
                    &b,
                );
            }
        }
    } else {
        let x0 = hbar.right as f32 - pxf(dpi, 22.0);
        let x1 = hbar.right as f32 - pxf(dpi, 16.0);
        draw_line(rt, x0, cy, x1, cy, MUTED, 1.0);
        draw_close_x(
            rt,
            hbar.right as f32 - pxf(dpi, 8.0),
            cy,
            pxf(dpi, 2.5),
            MUTED,
            dpi,
        );
    }
}
