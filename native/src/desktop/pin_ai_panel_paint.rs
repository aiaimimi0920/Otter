//! Double-buffered 100% solid opaque Direct2D + ClearType painter for the Alt+E Bottom AI Panel.
#[path = "pin_ai_panel_chrome.rs"]
pub(super) mod chrome;
#[path = "pin_ai_panel_icons.rs"]
pub(super) mod icons;

use crate::desktop::chrome_skin as skin;
#[path = "pin_ai_panel_rows.rs"]
mod rows;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_ai_panel_pixels_tests.rs"]
mod tests;
use super::{
    model::{AiTask, TaskStatus},
    panel_layout::{HitPart, PanelLayout, PrimarySlot, RowRects, ToggleKind},
    target::dip_px,
};
use crate::{
    desktop::{
        button_visual_scheme::d2d_color,
        pin_layer_tree_paint::{gdi_rgb, with_d2d},
    },
    ui_text::text as tr,
};
use icons::{draw_primary_icon, draw_toggle_icon};
use neuro_mini_ui::theme::Face;
use rows::{paint_task_row_shapes, paint_task_row_text};
use windows::core::w;
#[cfg(test)]
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
#[cfg(test)]
use windows::Win32::Graphics::Gdi::GdiFlush;
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, DrawTextW, SelectObject, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DRAW_TEXT_FORMAT, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FW_NORMAL, FW_SEMIBOLD, HDC,
    HFONT, OUT_DEFAULT_PRECIS,
};

pub(in crate::desktop) struct PaintState<'a> {
    pub mask_hint: bool,
    pub auto_hint: bool,
    pub editor_on_pin: bool,
    pub polish_enabled: bool,
    pub batch_mode: bool,
    pub extra_expand: bool,
    pub slot: PrimarySlot,
    pub tasks: &'a [AiTask],
    pub scroll_index: usize,
    pub editing_id: Option<u64>,
    pub editing_has_text: bool,
    pub hover: Option<HitPart>,
    pub pressed: Option<HitPart>,
}

fn to_d2d(r: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

unsafe fn make_font(dpi: u32, size_dip: i32, bold: bool, strikeout: bool) -> HFONT {
    CreateFontW(
        -dip_px(size_dip, dpi),
        0,
        0,
        0,
        if bold { FW_SEMIBOLD.0 } else { FW_NORMAL.0 } as i32,
        0,
        0,
        u32::from(strikeout),
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32,
        w!("Segoe UI"),
    )
}

unsafe fn draw_text_line(hdc: HDC, text: &str, mut rc: RECT, color: u32, flags: DRAW_TEXT_FORMAT) {
    SetTextColor(hdc, gdi_rgb(color));
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
}

pub(in crate::desktop) unsafe fn paint_panel(
    hdc: HDC,
    client: RECT,
    layout: &PanelLayout,
    state: &PaintState<'_>,
    dpi: u32,
) -> bool {
    let w = client.right - client.left;
    let s = dpi as f32 / 96.0;
    let start = state.scroll_index.min(layout.max_scroll);
    let visible = &state.tasks[start..start + layout.rows.len()];
    let painted = chrome::frame(
        hdc,
        client,
        dpi,
        |rt, brush| {
            for &(kind, rc) in &layout.toggles {
                let selected = match kind {
                    ToggleKind::AutoHint => state.auto_hint,
                    ToggleKind::EditorOnPin => state.editor_on_pin,
                    ToggleKind::FlowPolish => state.polish_enabled,
                    ToggleKind::BatchMode => state.batch_mode,
                    ToggleKind::ExtraExpand => state.extra_expand,
                };
                let hit = Some(HitPart::Toggle(kind));
                let ink = chrome::button(
                    rt,
                    brush,
                    rc,
                    Face::Segment { selected },
                    true,
                    state.hover == hit,
                    state.pressed == hit,
                );
                draw_toggle_icon(rt, brush, kind, rc, ink, s);
            }
            if let Some(x) = layout.top_divider_x {
                let x = x as f32 + 0.5;
                brush.SetColor(&d2d_color(skin::line(), 1.0));
                let top = dip_px(9, dpi) as f32;
                rt.DrawLine(
                    D2D_POINT_2F { x, y: top },
                    D2D_POINT_2F {
                        x,
                        y: top + dip_px(20, dpi) as f32,
                    },
                    brush,
                    1.0,
                    None,
                );
            }
            if let Some(rc) = layout.primary {
                let ink = chrome::button(
                    rt,
                    brush,
                    rc,
                    Face::Primary,
                    state.slot.enabled(),
                    state.hover == Some(HitPart::Primary),
                    state.pressed == Some(HitPart::Primary),
                );
                draw_primary_icon(rt, brush, state.slot, rc, ink, s);
            }
            if let Some(y) = layout.divider_y {
                let pad = dip_px(6, dpi) as f32;
                let y = y as f32 + 0.5;
                brush.SetColor(&d2d_color(skin::line(), 1.0));
                rt.DrawLine(
                    D2D_POINT_2F { x: pad, y },
                    D2D_POINT_2F {
                        x: w as f32 - pad,
                        y,
                    },
                    brush,
                    1.0,
                    None,
                );
            }
            for (row, task) in layout.rows.iter().zip(visible) {
                paint_task_row_shapes(rt, brush, row, task, state, s);
            }
        },
        |mem| {
            if visible.is_empty() {
                return;
            }
            let font_norm = make_font(dpi, 12, false, false);
            let font_bold = make_font(dpi, 12, true, false);
            let font_strike = make_font(dpi, 12, false, true);
            let old_font = SelectObject(mem, font_norm.into());
            if state.mask_hint {
                let tail = layout.primary.unwrap_or(layout.toggles[4].1);
                let rc = RECT {
                    left: tail.right + dip_px(4, dpi),
                    right: w - dip_px(6, dpi),
                    ..tail
                };
                draw_text_line(mem, tr("pin-ai-mask-send"), rc, skin::muted(), DT_CENTER);
            }
            for (row, task) in layout.rows.iter().zip(visible) {
                paint_task_row_text(
                    mem,
                    row,
                    task,
                    state,
                    font_norm,
                    font_bold,
                    font_strike,
                    dpi,
                );
            }
            let _ = SelectObject(mem, old_font);
            for f in [font_norm, font_bold, font_strike] {
                let _ = DeleteObject(f.into());
            }
        },
    );
    painted.is_ok() && state.mask_hint && !visible.is_empty()
}

unsafe fn draw_round_box(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rc: RECT,
    rad: f32,
    fill: u32,
    border: u32,
    s: f32,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(rc),
        radiusX: rad,
        radiusY: rad,
    };
    brush.SetColor(&d2d_color(fill, 1.0));
    rt.FillRoundedRectangle(&rr, brush);
    brush.SetColor(&d2d_color(border, 1.0));
    rt.DrawRoundedRectangle(&rr, brush, 1.0 * s, None);
}
