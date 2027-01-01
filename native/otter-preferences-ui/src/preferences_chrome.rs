//! Bridge only the existing preferences chrome roles during its synchronous paint pass.
//! Outside a frame, literal colors (notably the user's image and gradient samples) pass through.
use super::*;
use neuro_mini_ui::theme::Feedback;
use std::cell::Cell;
#[derive(Clone, Copy)]
enum Paint {
    Form(Graphite),
    Page(Graphite),
}
thread_local! { static PAINT: Cell<Option<Paint>> = const { Cell::new(None) }; }

pub(in super::super) struct Frame(Option<Paint>);
impl Frame {
    pub(in super::super) fn enter(theme: Graphite) -> Self {
        Self(PAINT.replace(Some(Paint::Form(theme))))
    }
    // Pages share controls with popups, but have their own card, tab and bar palette.
    pub(in super::super) fn page(theme: Graphite) -> Self {
        Self(PAINT.replace(Some(Paint::Page(theme))))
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
    match PAINT.get() {
        Some(Paint::Form(theme) | Paint::Page(theme)) => theme,
        None => Graphite::Dark,
    }
}
pub(super) fn switch_on() -> Option<(u32, u32)> {
    PAINT.get().map(|_| match current() {
        Graphite::Dark => (SIGNAL, ON_PRIMARY),
        Graphite::Light => (0x232d21, SIGNAL),
    })
}
pub(super) fn ink(color: u32) -> u32 {
    match PAINT.get() {
        _ if color == SEGMENT_INK => SIGNAL,
        Some(_) if color == SIGNAL => current().colors().accent,
        Some(Paint::Form(theme)) if color == DANGER => Feedback::Danger.ink(theme),
        _ => resolve(color),
    }
}
pub(super) fn resolve(color: u32) -> u32 {
    let Some(paint) = PAINT.get() else {
        return color;
    };
    let theme = current();
    let pair = |dark, light| {
        if theme == Graphite::Light {
            light
        } else {
            dark
        }
    };
    if let Paint::Page(_) = paint {
        match color {
            PANEL => return pair(0x1b1f26, 0xffffff),
            BAR => return pair(0x1c2026, 0xffffff),
            PANEL_SUB => return pair(0x171b21, 0xf5f7f8),
            CONTROL => return pair(0x232830, 0xf1f4f6),
            CONTROL_HOVER | ROW_HOVER => return pair(0x2c333e, 0xe4eaee),
            LINE | DIVIDER => return pair(0x2d333d, 0xdce1e4),
            LINE_HOT => return pair(0x3e4654, 0xc5ced4),
            MUTED => return pair(0x9aa5b3, 0x55616d),
            DISABLED => return pair(0x6f7a88, 0x7b8794),
            DANGER => return pair(0xfb7185, 0xb91c3b),
            _ => (),
        }
    }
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
        SIGNAL_SOFT => pair(0x2a321e, 0xe7f0d2),
        SIGNAL_LINE => pair(0x6f823f, 0x82965c),
        SEGMENT_ON if theme == Graphite::Light => 0x232d21,
        DANGER_SOFT if theme == Graphite::Light => 0xfdecef,
        DANGER_HOT if theme == Graphite::Light => 0xf9d7de,
        DANGER_LINE if theme == Graphite::Light => 0xe4a7af,
        SCROLL_THUMB => c.scroll,
        SCROLL_THUMB_HOT => c.muted,
        _ => color,
    }
}
