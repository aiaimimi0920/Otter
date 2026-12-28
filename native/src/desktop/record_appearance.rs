//! Applied Graphite appearance for modeless recording windows. No recording or edit state lives here.
use super::*;
use crate::desktop::chrome_skin::{self, Command};
#[cfg(test)]
pub(super) use crate::desktop::strip_theme::modeless::tracks;
pub(super) use crate::desktop::strip_theme::{current, modeless::attach};
use neuro_mini_ui::theme::{Face, Graphite, Interaction, Style};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_HOTLIGHT, ODS_SELECTED,
};

pub(super) fn interaction(item: &DRAWITEMSTRUCT) -> Interaction {
    let flags = item.itemState.0;
    if flags & ODS_DISABLED.0 != 0 {
        Interaction::Disabled
    } else if flags & ODS_SELECTED.0 != 0 {
        Interaction::Pressed
    } else if flags & ODS_HOTLIGHT.0 != 0
        || unsafe { !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid() }
    {
        Interaction::Hover
    } else {
        Interaction::Idle
    }
}

pub(super) fn button(item: &DRAWITEMSTRUCT, face: Face) -> Style {
    let mut style = current().style(face, interaction(item), item.itemState.0 & ODS_FOCUS.0 != 0);
    if let Some((ring, outer)) = style.focus {
        style.edge = if current() == Graphite::Light {
            outer
        } else {
            ring
        };
    }
    style
}

// A tint keeps stop/cut distinct from the primary action, including in light mode.
pub(super) fn danger(item: &DRAWITEMSTRUCT) -> (u32, u32, u32) {
    let s = chrome_skin::command(Command::Destructive, interaction(item), false);
    (s.fill, s.edge, s.ink)
}

pub(super) fn paused() -> u32 {
    match current() {
        Graphite::Light => 0x8D5006,
        Graphite::Dark => 0xFFBB4F,
    }
}
