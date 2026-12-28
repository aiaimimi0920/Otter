//! Graphite roles for host-drawn chrome.
//! Values are RGB; only the native cascade consumes raw Win32 COLORREFs.
use super::strip_theme::current;
use neuro_mini_ui::theme::{Face, Feedback, Interaction, Style};
use std::rc::Rc;
use windows::{core::Result, Win32::Foundation::HWND};

pub(super) unsafe fn repaint_editor<T>(route: &T, hwnd: HWND, edit: HWND) -> Result<()> {
    use windows::Win32::{Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::*};
    if hwnd.is_invalid() || GetWindowLongPtrW(hwnd, GWLP_USERDATA) != route as *const _ as isize {
        return Ok(());
    }
    InvalidateRect(Some(hwnd), None, false).ok()?;
    if !edit.is_invalid() && IsChild(hwnd, edit).as_bool() {
        InvalidateRect(Some(edit), None, false).ok()?;
    }
    Ok(())
}
pub(super) fn face(
    face: neuro_mini_ui::theme::Face,
    enabled: bool,
    hot: bool,
    pressed: bool,
    focus: bool,
) -> neuro_mini_ui::theme::Style {
    current().style(face, interaction(enabled, hot, pressed), focus)
}

/// The host owns the hit test. These roles resolve just the frame, never the action.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Standard,
    Primary,
    Active,
    Destructive,
}

pub(super) fn interaction(enabled: bool, hot: bool, pressed: bool) -> Interaction {
    if !enabled {
        Interaction::Disabled
    } else if pressed {
        Interaction::Pressed
    } else if hot {
        Interaction::Hover
    } else {
        Interaction::Idle
    }
}

pub(super) fn command(role: Command, state: Interaction, focus: bool) -> Style {
    use super::modal_shell::aa::mix;
    let t = current();
    if role == Command::Primary {
        return t.style(Face::Primary, state, focus);
    }
    let mut style = t.style(Face::Secondary, state, focus);
    let strength = match state {
        Interaction::Disabled => return style,
        Interaction::Idle => 10,
        Interaction::Hover => 17,
        Interaction::Pressed => 23,
    };
    let c = t.colors();
    match role {
        Command::Active => {
            style.fill = mix(c.panel, c.accent, strength, 100);
            style.ink = c.accent;
            style.edge = mix(c.edge, c.accent, 45, 100);
        }
        Command::Destructive => {
            style.fill = mix(c.panel, Feedback::Danger.mark(), strength, 100);
            style.ink = Feedback::Danger.ink(t);
            style.edge = style.ink;
        }
        _ => {}
    }
    style
}
macro_rules! roles {
    ($($role:ident),*) => {$(
        #[inline]
        pub(crate) fn $role()->u32 {
            current().colors().$role
        }
    )*};
}
roles!(
    background, panel, low, text, muted, dim, line, edge, control, hot, down, field, disabled,
    scroll, accent, switch_on, thumb_on
);

#[cfg(test)]
pub(crate) fn test_mode(mode: neuro_mini_ui::theme::Preference) {
    super::strip_theme::publish(mode)
}

pub(crate) fn danger() -> u32 {
    Feedback::Danger.ink(current())
}
pub(crate) fn success() -> u32 {
    Feedback::Success.ink(current())
}
pub(crate) fn bgr(rgb: u32) -> u32 {
    rgb.swap_bytes() >> 8
}

impl super::strip_theme::Themed for neuro_mini_ui::NoticeStack {
    unsafe fn repaint(&self, theme: neuro_mini_ui::theme::Graphite) -> Result<()> {
        self.set_theme(theme)
    }
}
pub(super) unsafe fn notices(owner: HWND) -> Result<Rc<neuro_mini_ui::NoticeStack>> {
    let stack = Rc::new(neuro_mini_ui::NoticeStack::themed(owner, current())?);
    super::strip_theme::watch(&stack)?;
    Ok(stack)
}
