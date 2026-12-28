//! Crop secondary property bar: mode-specific parameters (SeamHint toggle for StripCut
//! and shared split FillMode menu for unified Region crop/expand and StripInsert).
//! Sub-mode selection (Rect / StripCut / StripInsert) lives in the primary edit-strip Crop dropdown.
use super::super::{color_dialog, crop_input, file_dialog};
use super::*;
use crate::{editor_strip::StripFill, stroke_style::Color};
use neuro_mini_ui::{
    ColorAction, Icon, MenuItem, PropertyField as Field, PropertyKind as Kind, Rgba,
};

#[path = "crop_property_icons.rs"]
pub(in crate::desktop) mod icons;
#[cfg(test)]
pub(in crate::desktop) use icons::{fill_menu_icon, fill_split_icon};

const FILL_CHOICES: [FillChoice; 3] = [
    FillChoice::Sampled,
    FillChoice::Solid,
    FillChoice::Transparent,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::desktop) enum Mode {
    #[default]
    Rect,
    StripCut,
    StripInsert,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::desktop) enum FillChoice {
    #[default]
    Sampled,
    Solid,
    Transparent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) struct Options {
    pub mode: Mode,
    pub seam_hint: bool,
    pub fill_choice: FillChoice,
    pub solid_color: Color,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::Rect,
            seam_hint: false,
            fill_choice: FillChoice::Sampled,
            solid_color: Color(255, 255, 255),
        }
    }
}

impl Options {
    pub(in crate::desktop) fn strip_fill(self) -> StripFill {
        match self.fill_choice {
            FillChoice::Sampled => StripFill::Sampled,
            FillChoice::Solid => {
                let Color(r, g, b) = self.solid_color;
                StripFill::Solid([b, g, r, 255])
            }
            FillChoice::Transparent => StripFill::Transparent,
        }
    }
}

pub(in crate::desktop) fn fields_for(c: &Canvas, panel: HWND) -> Vec<Field> {
    let opts = c.crop_strip;
    let mut list = Vec::new();
    match opts.mode {
        Mode::StripCut => list.push(action_btn(
            CROP_SEAM_HINT,
            "crop-seam-line",
            icons::seam_icon(),
            opts.seam_hint,
        )),
        Mode::Rect | Mode::StripInsert => {
            let expanded = split::is_expanded(panel, CROP_FILL_MODE);
            list.push(action_btn(
                CROP_FILL_MODE,
                fill_label(opts.fill_choice),
                icons::fill_split_icon(opts.fill_choice, expanded),
                false,
            ));
        }
    }
    list
}

fn action_btn(id: u16, label: &'static str, icon: Icon, active: bool) -> Field {
    Field {
        id,
        label: crate::ui_text::text(label),
        icon: Some(icon),
        kind: Kind::Action {
            value: String::new(),
            active,
            width: 28,
        },
    }
}

fn fill_label(choice: FillChoice) -> &'static str {
    match choice {
        FillChoice::Sampled => "crop-fill-sampled",
        FillChoice::Solid => "crop-fill-solid",
        FillChoice::Transparent => "crop-fill-transparent",
    }
}

pub(super) unsafe fn execute(
    owner: HWND,
    state: &State,
    id: u16,
    target: &MenuTarget,
    open_menu: bool,
) -> Result<()> {
    if id == CROP_FILL_MODE && open_menu {
        return execute_fill_menu(owner, state, target);
    }
    if !is_active_crop(owner, state, target) {
        return Ok(());
    }
    crop_input::preview::hide(state);
    let mut c = state.canvas.borrow_mut();
    match (id, c.crop_strip.mode) {
        (CROP_SEAM_HINT, Mode::StripCut) => {
            c.cancel_gesture();
            c.crop_strip.seam_hint = !c.crop_strip.seam_hint;
        }
        (CROP_FILL_MODE, Mode::Rect | Mode::StripInsert) => {
            c.crop_strip.fill_choice = match c.crop_strip.fill_choice {
                FillChoice::Sampled => FillChoice::Solid,
                FillChoice::Solid => FillChoice::Transparent,
                FillChoice::Transparent => FillChoice::Sampled,
            };
        }
        _ => {}
    }
    Ok(())
}

fn is_active_crop(owner: HWND, state: &State, target: &MenuTarget) -> bool {
    state.canvas.borrow().crop_mode && menus::valid_target(owner, state, target)
}

fn is_active_fill_mode(owner: HWND, state: &State, target: &MenuTarget) -> bool {
    is_active_crop(owner, state, target)
        && matches!(
            state.canvas.borrow().crop_strip.mode,
            Mode::Rect | Mode::StripInsert
        )
}

unsafe fn execute_fill_menu(owner: HWND, state: &State, target: &MenuTarget) -> Result<()> {
    let panel = state.tool_panel.get();
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, CROP_FILL_MODE) else {
        return Ok(());
    };
    let (current, solid_color) = {
        let c = state.canvas.borrow();
        if !c.crop_mode || !matches!(c.crop_strip.mode, Mode::Rect | Mode::StripInsert) {
            return Ok(());
        }
        (c.crop_strip.fill_choice, c.crop_strip.solid_color)
    };
    let entries: Vec<MenuItem> = FILL_CHOICES
        .iter()
        .enumerate()
        .map(|(i, &choice)| MenuItem {
            id: i as u16 + 1,
            label: crate::ui_text::text(fill_label(choice)).to_owned(),
            shortcut: String::new(),
            icon: icons::fill_menu_icon(choice),
            selected: choice == current,
            enabled: true,
        })
        .collect();
    let popup_owner = neuro_mini_ui::property_window(panel).unwrap_or(panel);
    let selected = {
        let Some(_guard) = file_dialog::Guard::begin(&state.file_dialog) else {
            return Ok(());
        };
        crate::desktop::strip_theme::track_menu(popup_owner, anchor, entries, false)?
    };
    let Some(picked) = selected
        .and_then(|v| {
            usize::from(v)
                .checked_sub(1)
                .and_then(|i| FILL_CHOICES.get(i))
        })
        .copied()
    else {
        return Ok(());
    };
    if !is_active_fill_mode(owner, state, target) {
        return Ok(());
    }
    state.canvas.borrow_mut().crop_strip.fill_choice = picked;
    if picked == FillChoice::Solid {
        let Color(r, g, b) = solid_color;
        let colors = state.edit_palette.borrow().colors.clone();
        let palette = colors.into_iter().filter(|p| p.a == 255).collect();
        let result = {
            let Some(_guard) = file_dialog::Guard::begin(&state.file_dialog) else {
                return Ok(());
            };
            color_dialog::track(
                popup_owner,
                anchor,
                color_dialog::Options {
                    initial: Rgba::rgb(r, g, b),
                    palette,
                    allow_alpha: false,
                    screen_pick: false,
                },
            )?
        };
        if let ColorAction::Apply(rgba) = result.action {
            if is_active_fill_mode(owner, state, target) {
                state.canvas.borrow_mut().crop_strip.solid_color = Color(rgba.r, rgba.g, rgba.b);
            }
        }
    }
    Ok(())
}
