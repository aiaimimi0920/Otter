//! HWND-owned parsed control colors; EDIT/Select share validation, release, and GDI alpha composition.
use crate::{
    surface_color::Color,
    surface_scene::{Kind, Node},
};
use std::collections::HashMap;
use windows::core::{w, Error, Result};
use windows::Win32::Foundation::{COLORREF, E_INVALIDARG, HANDLE, HWND};
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, RemovePropW, SetPropW};
const KEY: windows::core::PCWSTR = w!("Otter.Surface.Control.Color");
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Palette {
    pub foreground: Option<Color>,
    pub background: Option<Color>,
}
pub(super) type Declarations<'a> = HashMap<&'a str, Palette>;

// Preserve presence separately from the paint frame's computed defaults: explicit black and
// #111720 are still scene data. Parse only at mount, never in paint or input delivery.
pub(super) fn collect<'a>(
    node: &'a Node,
    nodes: &mut HashMap<&'a str, &'a Node>,
    mut declarations: Option<&mut Declarations<'a>>,
    inherited: Option<Color>,
) {
    if !node.visible() {
        return;
    }
    let parse = |name: &str, base| {
        node.style()
            .get(name)
            .and_then(|v| v.as_str())
            .and_then(|value| Color::parse(value, base))
    };
    let declared = declarations
        .as_ref()
        .and_then(|_| parse("color", inherited.unwrap_or(Color::BLACK)));
    let computed = declared.or(inherited);
    if matches!(
        node.kind(),
        Kind::Input | Kind::Textarea | Kind::Number | Kind::Switch | Kind::Select | Kind::Slider
    ) {
        nodes.insert(node.id(), node);
        if let Some(map) = declarations.as_deref_mut() {
            // Node::style() synthesizes textarea defaults. Keep the computed color for
            // currentcolor resolution but only mount channels the scene actually supplied.
            let foreground = declared.filter(|_| node.explicit_style("color"));
            let background = parse("background", computed.unwrap_or(Color::BLACK))
                .filter(|_| node.explicit_style("background"));
            map.insert(
                node.id(),
                Palette {
                    foreground,
                    background,
                },
            );
        }
    }
    for child in node.visible_children() {
        collect(child, nodes, declarations.as_deref_mut(), computed);
    }
}

fn rgb(color: COLORREF) -> [u8; 3] {
    let [r, g, b, _] = color.0.to_le_bytes();
    [r, g, b]
}
// Correct only an unspecified channel. Two explicit colors (including alpha) are left alone.
pub(super) fn readable(candidate: COLORREF, against: COLORREF) -> COLORREF {
    use crate::wcag_contrast::{contrast_ratio, BLACK, WHITE};
    let against = rgb(against);
    if contrast_ratio(rgb(candidate), against) >= 4.5 {
        candidate
    } else if contrast_ratio(BLACK, against) > contrast_ratio(WHITE, against) {
        COLORREF(0)
    } else {
        COLORREF(0xffffff)
    }
}
impl Palette {
    pub(super) fn resolve(self, base: COLORREF, ink: COLORREF) -> (COLORREF, COLORREF) {
        let mut bg = blend(self.background, base);
        if self.background.is_none() && self.foreground.is_some_and(|c| c.0[3] == 1.) {
            bg = readable(bg, blend(self.foreground, bg));
        }
        let text = match self.foreground {
            Some(value) => blend(Some(value), bg),
            None if self.background.is_some() => readable(ink, bg),
            None => ink,
        };
        (bg, text)
    }
}
pub(super) unsafe fn current(hwnd: HWND) -> Palette {
    let pointer = GetPropW(hwnd, KEY).0.cast::<Palette>();
    if pointer.is_null() {
        Palette::default()
    } else {
        *pointer
    }
}
pub(super) unsafe fn clear(hwnd: HWND) {
    if let Ok(value) = RemovePropW(hwnd, KEY) {
        if !value.is_invalid() {
            drop(Box::from_raw(value.0.cast::<Palette>()));
        }
    }
}
pub(super) fn update(hwnd: HWND, value: Palette) -> Result<bool> {
    if [value.foreground, value.background]
        .into_iter()
        .flatten()
        .any(|c| {
            c.0.iter()
                .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
        })
    {
        return Err(Error::new(E_INVALIDARG, "Invalid control color"));
    }
    unsafe {
        if current(hwnd) == value {
            return Ok(false);
        }
        if value == Palette::default() {
            clear(hwnd);
        } else {
            let old = GetPropW(hwnd, KEY);
            let mut owned = Box::new(value);
            SetPropW(
                hwnd,
                KEY,
                Some(HANDLE((&mut *owned as *mut Palette).cast())),
            )?;
            let _ = Box::into_raw(owned);
            if !old.is_invalid() {
                drop(Box::from_raw(old.0.cast::<Palette>()));
            }
        }
    }
    Ok(true)
}
pub(super) fn blend(color: Option<Color>, background: COLORREF) -> COLORREF {
    let Some(Color(rgba)) = color else {
        return background;
    };
    let mut value = 0;
    for (i, channel) in rgba[..3].iter().enumerate() {
        let base = ((background.0 >> (i * 8)) & 255) as f32;
        value |= ((channel * 255. * rgba[3] + base * (1. - rgba[3])).round() as u32) << (i * 8);
    }
    COLORREF(value)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn surface_control_color_alpha_preserves_background_and_channel_order() {
        let base = COLORREF(0x563412);
        assert_eq!(blend(None, base), base);
        assert_eq!(blend(Some(Color([1., 0., 0., 0.])), base), base);
        assert_eq!(blend(Some(Color([1., 0., 0., 1.])), base), COLORREF(255));
        assert_eq!(
            blend(Some(Color([1., 0., 0., 0.5])), base),
            COLORREF(0x2b1a89)
        );
        let (black, white) = (COLORREF(0), COLORREF(0xffffff));
        let authored = Some(Color::BLACK);
        for (foreground, background, expected) in [
            (authored, None, (white, black)),
            (None, authored, (black, white)),
            (authored, authored, (black, black)),
        ] {
            let palette = Palette {
                foreground,
                background,
            };
            assert_eq!(palette.resolve(black, black), expected);
        }
    }
    #[test]
    fn surface_control_color_invalid_values_are_rejected_before_hwnd_access() {
        for value in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
            let color = Some(Color([value, 0., 0., 1.]));
            assert!(update(
                HWND::default(),
                Palette {
                    foreground: color,
                    background: None
                }
            )
            .is_err());
            assert!(update(
                HWND::default(),
                Palette {
                    foreground: None,
                    background: color
                }
            )
            .is_err());
        }
    }
}
