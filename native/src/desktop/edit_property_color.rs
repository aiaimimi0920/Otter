//! Adapt HSV popups to annotation styles; themes own drafts only, while the application owns targets, history, and session palettes.
use super::*;
use crate::stroke_style::{Color, StrokeStyle};
use neuro_mini_ui::{ColorAction, ColorResult, Rgba};
fn initial(style: StrokeStyle, fill: bool) -> Rgba {
    let Color(r, g, b) = if fill {
        style.fill().unwrap_or(style.color())
    } else {
        style.color()
    };
    let alpha = if fill {
        if style.fill().is_some() {
            style.paint_alpha().fill()
        } else {
            0.0
        }
    } else {
        style.paint_alpha().stroke()
    };
    Rgba {
        r,
        g,
        b,
        a: (alpha * 255.0).round() as u8,
    }
}
#[cfg(test)]
fn icons() -> neuro_mini_ui::ColorIcons {
    use neuro_mini_ui::{ColorIcons, Icon};
    ColorIcons {
        eyedropper: Icon::svg(include_str!("../../assets/edit-strip/ColorEyedropper.svg")),
        remove: Icon::svg(include_str!("../../assets/edit-strip/ColorRemove.svg")),
        apply: Icon::svg(include_str!("../../assets/edit-strip/ColorApply.svg")),
    }
}
pub(super) unsafe fn execute(
    owner: HWND,
    state: &State,
    id: u16,
    anchor: RECT,
    target: &MenuTarget,
) -> Result<()> {
    let options = {
        let c = state.canvas.borrow();
        let Some(v) = fields::view(&c) else {
            return Ok(());
        };
        super::super::color_dialog::Options {
            initial: if id == SOLID_COLOR {
                let Some(Color(r, g, b)) = v.style.solid_mask() else {
                    return Ok(());
                };
                Rgba::rgb(r, g, b)
            } else if id == LEADER_COLOR {
                let (Color(r, g, b), a) = v
                    .selected
                    .and_then(|i| c.editor.elements()[i].text.as_ref())
                    .and_then(|t| t.leader_color())
                    .unwrap_or((
                        c.tool_profiles.callout_style.leader_color,
                        c.tool_profiles.callout_style.leader_alpha,
                    ));
                Rgba {
                    r,
                    g,
                    b,
                    a: (a * 255.0).round() as u8,
                }
            } else {
                initial(v.style, id == FILL)
            },
            palette: state
                .edit_palette
                .borrow()
                .colors
                .iter()
                .copied()
                .filter(|p| id != SOLID_COLOR || p.a == 255)
                .collect(),
            allow_alpha: id != SOLID_COLOR,
            screen_pick: id != SOLID_COLOR && v.selected.is_none(),
        }
    };
    let result = {
        let Some(_modal) = super::super::file_dialog::Guard::begin(&state.file_dialog) else {
            return Ok(());
        };
        let panel = state.tool_panel.get();
        let popup_owner = neuro_mini_ui::property_window(panel).unwrap_or(panel);
        super::super::color_dialog::track(popup_owner, anchor, options)?
    };
    accept(owner, state, id, target, result)
}
unsafe fn accept(
    owner: HWND,
    state: &State,
    id: u16,
    target: &MenuTarget,
    result: ColorResult,
) -> Result<()> {
    // Validate evidence first, then independently delete defaults; deletion itself changes default style and must not wrongly reject subsequent Apply.
    let valid = menus::valid_target(owner, state, target);
    if id == SOLID_COLOR {
        if valid {
            apply_mask(&mut state.canvas.borrow_mut(), result.action);
        }
        return Ok(());
    }
    state
        .edit_palette
        .borrow_mut()
        .record(state, result.palette, result.removed);
    if !valid {
        return Ok(());
    }
    match result.action {
        ColorAction::Apply(color) => {
            if id == LEADER_COLOR {
                apply::leader_rgba(&mut state.canvas.borrow_mut(), color)?;
            } else {
                apply::rgba(&mut state.canvas.borrow_mut(), id == FILL, color);
            }
            state.edit_palette.borrow_mut().active = color;
        }
        ColorAction::ScreenPick => super::super::screen_color::start_palette(owner, state)?,
        ColorAction::Cancel => (),
    }
    Ok(())
}
pub(super) fn apply_mask(c: &mut Canvas, action: ColorAction) {
    let ColorAction::Apply(rgb) = action else {
        return;
    };
    let Some(v) = fields::view(c) else { return };
    if v.tool == crate::editor::Tool::Mosaic && v.style.solid_mask().is_some() {
        apply::restyle(
            c,
            v.selected,
            v.style.with_solid_mask(Some(Color(rgb.r, rgb.g, rgb.b))),
        );
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "edit_property_color_tests.rs"]
mod tests;
