//! Unified modern-inspector color picker facade; replaces legacy ChooseColorW and fixes topmost Z-order across all desktop entry points.
use crate::stroke_style::Color;
use neuro_mini_ui::{ColorAction, ColorResult, Rgba};
use std::cell::{Cell, RefCell};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{DeleteObject, HFONT, HGDIOBJ},
        UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect},
    },
};

#[path = "color_picker_controls.rs"]
mod controls;
#[path = "color_picker_input.rs"]
mod input;
#[path = "color_picker_layout.rs"]
mod layout;
#[path = "color_picker_paint.rs"]
mod paint;
#[path = "color_picker_value.rs"]
mod value;

#[cfg(test)]
thread_local! {
    pub(super) static ON_OPEN: Cell<Option<fn(HWND)>> = const { Cell::new(None) };
}

pub(super) struct Options {
    pub initial: Rgba,
    pub palette: Vec<Rgba>,
    pub allow_alpha: bool,
    pub screen_pick: bool,
}

struct Data {
    modal_owner: HWND,
    draft_form: Option<neuro_mini_ui::form::Form>,
    initial: Rgba,
    value: Cell<value::Hsva>,
    mode: Cell<value::CodeMode>,
    palette: RefCell<Vec<Rgba>>,
    removed: RefCell<Vec<Rgba>>,
    selected: Cell<Option<usize>>,
    hot_swatch: Cell<Option<usize>>,
    hot_remove: Cell<bool>,
    scroll: Cell<i32>,
    drag: Cell<Option<u8>>,
    updating: Cell<bool>,
    closed: Cell<bool>,
    action: Cell<ColorAction>,
    error: RefCell<Option<Error>>,
    layout: layout::Layout,
    renderer: paint::Renderer,
    font: HFONT,
    small_font: HFONT,
}

impl Drop for Data {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.font.0));
            let _ = DeleteObject(HGDIOBJ(self.small_font.0));
        }
    }
}

pub(super) unsafe fn track(owner: HWND, anchor: RECT, options: Options) -> Result<ColorResult> {
    input::track(owner, anchor, options, None)
}

pub(super) unsafe fn cursor_anchor(fallback_hwnd: HWND) -> RECT {
    let mut pt = POINT::default();
    if GetCursorPos(&mut pt).is_ok() {
        return RECT {
            left: pt.x - 14,
            top: pt.y - 14,
            right: pt.x + 14,
            bottom: pt.y + 4,
        };
    }
    let mut rc = RECT::default();
    if !fallback_hwnd.is_invalid() && GetWindowRect(fallback_hwnd, &mut rc).is_ok() {
        return RECT {
            left: rc.left + 16,
            top: rc.top + 16,
            right: rc.left + 44,
            bottom: rc.top + 44,
        };
    }
    RECT {
        left: 120,
        top: 120,
        right: 148,
        bottom: 148,
    }
}

pub(super) unsafe fn choose_anchored(hwnd: HWND, color: Color, anchor: RECT) -> Option<Color> {
    choose_at(hwnd, color, anchor, None)
}

pub(super) unsafe fn choose_for_form(
    hwnd: HWND,
    color: Color,
    form: &neuro_mini_ui::form::Form,
) -> Option<Color> {
    choose_at(hwnd, color, cursor_anchor(hwnd), Some(form.clone()))
}

unsafe fn choose_at(
    hwnd: HWND,
    color: Color,
    anchor: RECT,
    draft_form: Option<neuro_mini_ui::form::Form>,
) -> Option<Color> {
    let Color(r, g, b) = color;
    let res = input::track(
        hwnd,
        anchor,
        Options {
            initial: Rgba::rgb(r, g, b),
            palette: value::default_opaque_palette(),
            allow_alpha: false,
            screen_pick: false,
        },
        draft_form,
    )
    .ok()?;
    match res.action {
        ColorAction::Apply(c) => Some(Color(c.r, c.g, c.b)),
        _ => None,
    }
}

pub(super) unsafe fn choose(hwnd: HWND, color: Color) -> Option<Color> {
    choose_anchored(hwnd, color, cursor_anchor(hwnd))
}

pub(super) fn parse_hex(text: &str) -> Option<Color> {
    if text.len() != 7
        || !text.starts_with('#')
        || !text.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    {
        return None;
    }
    let value = u32::from_str_radix(&text[1..], 16).ok()?;
    Some(Color((value >> 16) as u8, (value >> 8) as u8, value as u8))
}

pub(super) fn hex(Color(r, g, b): Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn html_rgb_roundtrip_keeps_channel_order_and_rejects_non_rgb_input() {
        assert_eq!(hex(parse_hex("#A10fC3").unwrap()), "#a10fc3");
        for value in [
            "",
            "transparent",
            "#fff",
            "#12345678",
            "#12zz34",
            "＃123456",
        ] {
            assert!(parse_hex(value).is_none());
        }
    }
}
