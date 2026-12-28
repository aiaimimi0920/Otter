//! Bridge only the existing preferences chrome roles during its synchronous paint pass.
//! Outside a frame, literal colors (notably the user's image and gradient samples) pass through.
use super::*;
use neuro_mini_ui::theme::Feedback;
use std::cell::Cell;
thread_local! { static PAINT: Cell<Option<Graphite>> = const { Cell::new(None) }; }

pub(in super::super) struct Frame(Option<Graphite>);
impl Frame {
    pub(in super::super) fn enter(theme: Graphite) -> Self {
        Self(PAINT.replace(Some(theme)))
    }
    // Sample RGB is document content, even when equal to a chrome role.
    pub(in super::super) fn literal() -> Self {
        Self(PAINT.replace(None))
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        PAINT.set(self.0);
    }
}
pub(super) fn current() -> Graphite {
    PAINT.get().unwrap_or(Graphite::Dark)
}
pub(super) fn ink(color: u32) -> u32 {
    match PAINT.get() {
        Some(theme) if color == SIGNAL => theme.colors().accent,
        Some(theme) if color == DANGER => Feedback::Danger.ink(theme),
        _ => resolve(color),
    }
}
pub(super) fn resolve(color: u32) -> u32 {
    let Some(theme) = PAINT.get() else {
        return color;
    };
    let c = theme.colors();
    match color {
        SURFACE => c.background,
        PANEL => c.panel,
        PANEL_SUB => c.low,
        CONTROL => c.control,
        CONTROL_HOVER | ROW_HOVER => c.hot,
        LINE | DIVIDER => c.line,
        LINE_HOT => c.edge,
        TEXT => c.text,
        MUTED => c.muted,
        DISABLED => c.disabled,
        SIGNAL_SOFT => {
            if theme == Graphite::Light {
                0xedf4d9
            } else {
                0x303823
            }
        }
        SIGNAL_LINE => {
            if theme == Graphite::Light {
                0x879960
            } else {
                0x758645
            }
        }
        DANGER_SOFT if theme == Graphite::Light => 0xffedf0,
        DANGER_LINE if theme == Graphite::Light => 0xe4a7af,
        SCROLL_THUMB => c.scroll,
        SCROLL_THUMB_HOT => c.muted,
        _ => color,
    }
}
