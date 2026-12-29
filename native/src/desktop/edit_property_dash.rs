//! One line-style projection for pin and overlay menus and their dropdown triggers.
use crate::stroke_style::DashPattern;
use neuro_mini_ui::{Icon, PropertyField, PropertyKind};

// The trigger's 14 DIP icon origin is 7 DIP from the left. Its 22 DIP swatch
// occupies the value slot (7..29), never the separate caret. The square menu
// slot scales the same strokes to 15 DIP. All paths include both round caps.
fn preview(pattern: DashPattern, trigger: bool) -> Icon {
    macro_rules! swatch {
        ($size:literal, $y:literal, $pattern:literal) => {
            Icon::svg(concat!(
                r#"<svg fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" viewBox="0 0 "#,
                $size, " ", $size, r#""><path d="M1 "#, $y, r#"H21" "#, $pattern, "/></svg>"
            ))
        };
    }
    macro_rules! both {
        ($pattern:literal) => {
            if trigger {
                swatch!(14, 7, $pattern)
            } else {
                swatch!(22, 11, $pattern)
            }
        };
    }
    match pattern {
        DashPattern::Solid => both!(""),
        DashPattern::Dash => both!(r#"stroke-dasharray="4 4""#),
        DashPattern::DashDot => both!(r#"stroke-dasharray="0.1 4.875""#),
    }
}

pub(super) fn field(pattern: DashPattern) -> PropertyField {
    PropertyField {
        id: super::DASH,
        label: crate::ui_text::text("edit-line-style"),
        icon: Some(preview(pattern, true)),
        kind: PropertyKind::Dropdown {
            value: String::new(),
            width: 46,
        },
    }
}

pub(in crate::desktop) fn choices(pattern: DashPattern) -> (Vec<(String, Icon)>, usize, bool) {
    // Preserve the menu indices consumed by edit_property_apply::value.
    let rows = [
        (DashPattern::Solid, "edit-solid-line"),
        (DashPattern::Dash, "edit-dashed-line"),
        (DashPattern::DashDot, "edit-dotted-line"),
    ];
    let current = rows.iter().position(|&(p, _)| p == pattern).unwrap();
    let items = rows.map(|(p, key)| (crate::ui_text::text(key).to_owned(), preview(p, false)));
    (items.into(), current, true)
}
