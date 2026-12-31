//! Native tool-property entry. Hold no model borrows during modal dialogs, and recheck HWND afterward.
use super::context_menu as menu;
use super::State;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

/// Centralize style commands in the property owner; unrecognized commands have no side effects, and callers still perform unified menu cleanup.
pub(super) unsafe fn execute(
    hwnd: HWND,
    state: &State,
    command: usize,
) -> windows::core::Result<bool> {
    match command {
        menu::COLOR => choose_color(hwnd, state, false),
        menu::FILL_COLOR => choose_color(hwnd, state, true),
        super::screen_color::STROKE | super::screen_color::FILL => {
            super::screen_color::start(hwnd, state, command == super::screen_color::FILL)?
        }
        menu::WIDTH_DOWN => adjust_width(state, -1.0),
        menu::WIDTH_UP => adjust_width(state, 1.0),
        menu::RADIUS_DOWN => adjust_radius(hwnd, state, -1.0),
        menu::RADIUS_UP => adjust_radius(hwnd, state, 1.0),
        0x44 => cycle_dash(state),
        0x21 => adjust_sides(state, 1),
        0x22 => adjust_sides(state, -1),
        0x4F => cycle_opacity(state),
        0x46 => toggle_fill(state),
        _ => return Ok(false),
    }
    Ok(true)
}
pub(super) unsafe fn choose_color(hwnd: HWND, state: &State, fill: bool) {
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    let (stamp, tool) = {
        let canvas = state.canvas.borrow();
        (canvas.editor.document_stamp(), canvas.tool)
    };
    let style = state.canvas.borrow().editor.style();
    state.canvas.borrow_mut().cancel_gesture();
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
    let initial_rgb = if fill {
        style.fill().unwrap_or(style.color())
    } else {
        style.color()
    };
    let initial_alpha = if fill {
        if style.fill().is_some() {
            style.paint_alpha().fill()
        } else {
            0.0
        }
    } else {
        style.paint_alpha().stroke()
    };
    let anchor = super::color_dialog::cursor_anchor(hwnd);
    let palette = state.edit_palette.borrow().colors.clone();
    let Ok(result) = super::color_dialog::track(
        hwnd,
        anchor,
        super::color_dialog::Options {
            initial: neuro_mini_ui::Rgba {
                r: initial_rgb.0,
                g: initial_rgb.1,
                b: initial_rgb.2,
                a: (initial_alpha * 255.0).round() as u8,
            },
            palette,
            allow_alpha: true,
            screen_pick: true,
        },
    ) else {
        return;
    };
    if !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    state
        .edit_palette
        .borrow_mut()
        .record(state, result.palette, result.removed);
    match result.action {
        neuro_mini_ui::ColorAction::Apply(rgba) => {
            let mut canvas = state.canvas.borrow_mut();
            if !stamp.matches(&canvas.editor) || canvas.tool != tool {
                return;
            }
            let cur = canvas.editor.style();
            let old_alpha = cur.paint_alpha();
            let a = rgba.a as f32 / 255.0;
            let next = if fill {
                cur.with_fill(
                    (rgba.a != 0).then_some(crate::stroke_style::Color(rgba.r, rgba.g, rgba.b)),
                )
                .with_paint_alpha(
                    crate::stroke_style::PaintAlpha::new(old_alpha.stroke(), a).unwrap(),
                )
            } else {
                cur.with_color(if rgba.a == 0 {
                    cur.color()
                } else {
                    crate::stroke_style::Color(rgba.r, rgba.g, rgba.b)
                })
                .with_paint_alpha(
                    crate::stroke_style::PaintAlpha::new(a, old_alpha.fill()).unwrap(),
                )
            };
            canvas.editor.set_style(next);
            state.appearance.remember_from_canvas(&mut canvas);
            state.edit_palette.borrow_mut().active = rgba;
        }
        neuro_mini_ui::ColorAction::ScreenPick => {
            drop(_dialog);
            let _ = super::screen_color::start(hwnd, state, fill);
        }
        neuro_mini_ui::ColorAction::Cancel => {}
    }
}

pub(super) fn adjust_width(state: &State, increment: f32) {
    let mut canvas = state.canvas.borrow_mut();
    if canvas.tool == crate::editor::Tool::MagicEraser {
        if canvas.inpaint_draft.is_none() && increment.is_finite() {
            let profile = &mut canvas.tool_profiles.magic_eraser;
            if profile.mode == crate::tool_profiles::inpaint::MagicEraserMode::Brush {
                profile.set_brush_size((profile.brush_size + increment).clamp(14., 48.));
            }
        }
        return;
    }
    let style = canvas.editor.style();
    if let Some(style) = width_style(canvas.tool, style, increment) {
        canvas.editor.set_style(style);
        state.appearance.remember_from_canvas(&mut canvas);
    }
}

pub(super) fn toggle_fill(state: &State) {
    let mut canvas = state.canvas.borrow_mut();
    let style = canvas.editor.style();
    let fill = if style.fill().is_some() {
        None
    } else {
        Some(style.color())
    };
    canvas.editor.set_style(style.with_fill(fill));
    state.appearance.remember_from_canvas(&mut canvas);
}

pub(super) unsafe fn adjust_radius(hwnd: HWND, state: &State, increment: f32) {
    if !increment.is_finite() {
        return;
    }
    let blur = {
        let canvas = state.canvas.borrow();
        canvas.tool == crate::editor::Tool::Blur
            || super::blur_input::selected_strength(&canvas).is_some()
    };
    if blur {
        super::blur_input::adjust_strength(hwnd, state, increment);
        state
            .appearance
            .remember_from_canvas(&mut state.canvas.borrow_mut());
        return;
    }
    let mut canvas = state.canvas.borrow_mut();
    if canvas.tool == crate::editor::Tool::Serial {
        let radius =
            (canvas.tool_profiles.serial_radius() as f32 + increment).clamp(8.0, 999.0) as u16;
        canvas.tool_profiles.set_serial_radius(radius);
        state.appearance.remember_from_canvas(&mut canvas);
        return;
    }
    let style = canvas.editor.style();
    if canvas.tool == crate::editor::Tool::Mosaic {
        if let Some(style) = mosaic_style(style, increment) {
            canvas.editor.set_style(style);
            state.appearance.remember_from_canvas(&mut canvas);
        }
        return;
    }
    canvas.editor.set_style(radius_style(style, increment));
    state.appearance.remember_from_canvas(&mut canvas);
}

fn radius_style(
    style: crate::stroke_style::StrokeStyle,
    increment: f32,
) -> crate::stroke_style::StrokeStyle {
    let radius = (style.corner_radius() + increment).clamp(0.0, 999.0);
    style.with_corner_radius_value(radius).unwrap()
}
fn width_style(
    tool: crate::editor::Tool,
    style: crate::stroke_style::StrokeStyle,
    increment: f32,
) -> Option<crate::stroke_style::StrokeStyle> {
    if !increment.is_finite() {
        return None;
    }
    let (min, max) = super::numeric_style::Kind::width(tool).bounds();
    style.with_width_value((style.width() + increment).clamp(min, max))
}
fn mosaic_style(
    style: crate::stroke_style::StrokeStyle,
    increment: f32,
) -> Option<crate::stroke_style::StrokeStyle> {
    if !increment.is_finite() {
        return None;
    }
    let (min, max) = super::numeric_style::Kind::MosaicCell.bounds();
    style.with_mosaic_cell_value((style.mosaic_cell() + increment).clamp(min, max))
}

pub(super) fn cycle_opacity(state: &State) {
    let mut canvas = state.canvas.borrow_mut();
    let style = canvas.editor.style();
    let opacity = if style.opacity() >= 1.0 {
        0.25
    } else {
        (style.opacity() + 0.25).min(1.0)
    };
    canvas
        .editor
        .set_style(style.with_opacity(opacity).unwrap());
    state.appearance.remember_from_canvas(&mut canvas);
}

pub(super) fn cycle_dash(state: &State) {
    let mut canvas = state.canvas.borrow_mut();
    let style = canvas.editor.style();
    canvas
        .editor
        .set_style(style.with_dash(style.dash().next()));
    state.appearance.remember_from_canvas(&mut canvas);
}

pub(super) fn adjust_sides(state: &State, increment: i8) {
    let mut canvas = state.canvas.borrow_mut();
    let style = canvas.editor.style();
    let sides = (style.sides() as i16 + increment as i16).clamp(3, 12) as u8;
    canvas.editor.set_style(style.with_sides(sides));
    state.appearance.remember_from_canvas(&mut canvas);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{editor::Tool, stroke_style::StrokeStyle};
    #[test]
    fn width_controls_share_tool_specific_limits_and_keep_fractions() {
        let style = StrokeStyle::default().with_width(199.5).unwrap();
        for tool in [Tool::Blur, Tool::Mosaic] {
            assert_eq!(width_style(tool, style, 1.0).unwrap().width(), 200.0);
            assert_eq!(width_style(tool, style, -500.0).unwrap().width(), 4.0);
        }
        assert_eq!(width_style(Tool::Brush, style, 1.0).unwrap().width(), 200.5);
        assert_eq!(width_style(Tool::Eraser, style, 1.0).unwrap().width(), 96.0);
        assert!(width_style(Tool::Blur, style, f32::NAN).is_none());
    }
    #[test]
    fn plus_after_an_exact_large_entry_never_shrinks_the_shape() {
        let style = StrokeStyle::default()
            .with_width_value(600.5)
            .unwrap()
            .with_corner_radius_value(998.5)
            .unwrap();
        let up = width_style(Tool::Rectangle, style, 1.).unwrap();
        assert_eq!((up.width(), up.corner_radius()), (601.5, 998.5));
        assert_eq!(radius_style(up, 1.).corner_radius(), 999.);
        assert_eq!(radius_style(up, -1.).corner_radius(), 997.5);
        assert_eq!(width_style(Tool::Ellipse, up, -999.).unwrap().width(), 0.);
        assert_eq!(width_style(Tool::Brush, up, -999.).unwrap().width(), 1.);
    }
    #[test]
    fn mosaic_adjustment_does_not_truncate_fraction_or_change_other_fields() {
        let style = StrokeStyle::default().with_mosaic_cell_value(2.4).unwrap();
        let next = mosaic_style(style, 1.0).unwrap();
        assert_eq!(next.mosaic_cell(), 3.4);
        assert_eq!(next.width(), style.width());
        assert_eq!(next.color(), style.color());
        assert_eq!(mosaic_style(style, -50.0).unwrap().mosaic_cell(), 2.0);
        assert_eq!(mosaic_style(style, 500.0).unwrap().mosaic_cell(), 64.0);
        assert!(mosaic_style(style, f32::INFINITY).is_none());
    }
}
