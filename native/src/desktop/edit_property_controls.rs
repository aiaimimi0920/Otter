//! Typed native field constructors and icons for the secondary edit strip.
use super::*;
pub(super) fn field(id: u16, label: &'static str, kind: Kind) -> Field {
    Field {
        id,
        label: crate::ui_text::text(label),
        icon: icon(id),
        kind,
    }
}
fn icon(id: u16) -> Option<neuro_mini_ui::Icon> {
    use neuro_mini_ui::Icon;
    macro_rules! svg {
        ($name:literal) => {
            Some(Icon::svg(include_str!(concat!(
                "../../assets/edit-strip/",
                $name,
                ".svg"
            ))))
        };
    }
    match id {
        WIDTH => svg!("PropertyLineWidth"),
        RADIUS => svg!("PropertyRadius"),
        EFFECT_RECT => svg!("PropertyMaskArea"),
        SOLID_MASK => svg!("PropertyMaskFill"),
        SERIAL_RADIUS => svg!("PropertySerialRadius"),
        STEP => svg!("PropertyStep"),
        OPACITY => svg!("PropertyOpacity"),
        SIDES => svg!("PropertyPolygonSides"),
        ARROW => svg!("PropertyArrowHead"),
        CALLOUT => svg!("PropertyCallout"),
        CALLOUT_CURVE => Some(Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="M4 18C6 7 18 17 20 6"/><path d="M15.5 6H20v4.5"/></svg>"#,
        )),
        ANGLE => svg!("PropertyAngleSnap"),
        GLOW => svg!("PropertyHighlighterGlow"),
        ONLY_MARKS => svg!("PropertyAnnotationsOnlyFocused"),
        SIZE => svg!("PropertyTextSize"),
        FONT => svg!("TextTool"),
        TEXT_SAMPLE => Some(Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="M3 8V3h5M3 16v5h5M16 21h5v-5M7 10V8h8v2M11 8v9M9 17h4"/><path d="M19 2l1.1 3L23 6l-2.9 1L19 10l-1-3-3-1 3-1Z"/></svg>"#,
        )),
        CELL => svg!("PropertyCellSize"),
        STRENGTH | SPOT_BLUR => svg!("PropertyBlurStrength"),
        SMOOTH => svg!("PropertySmoothing"),
        CONSTRAIN => svg!("PropertyConstrain"),
        RATIO => svg!("PropertyAspectRatio"),
        SHAPE => svg!("RectTool"),
        _ => None,
    }
}

pub(in crate::desktop) fn shape_icon(index: usize) -> neuro_mini_ui::Icon {
    use neuro_mini_ui::Icon;
    match index {
        1 => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2.5" y="4.5" width="19" height="15" rx="4.2" /></svg>"#,
        ),
        2 => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><ellipse cx="12" cy="12" rx="9.5" ry="7.5" /></svg>"#,
        ),
        _ => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2.5" y="4.5" width="19" height="15" /></svg>"#,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callout_and_arrow_have_distinct_supported_icons() {
        let icons = [CALLOUT, ARROW, FONT, TEXT_SAMPLE].map(|id| icon(id).unwrap());
        for (i, glyph) in icons.iter().enumerate() {
            glyph.validate().unwrap();
            assert!(!icons[..i].contains(glyph));
        }
        let mut effects: Vec<_> = [
            EFFECT_RECT,
            SOLID_MASK,
            CELL,
            STRENGTH,
            WIDTH,
            CONSTRAIN,
            SHAPE,
        ]
        .into_iter()
        .map(|id| icon(id).unwrap())
        .collect();
        effects.extend([
            neuro_mini_ui::Icon::svg(include_str!("../../assets/edit-strip/BlurTool.svg")),
            neuro_mini_ui::Icon::svg(include_str!("../../assets/edit-strip/MosaicTool.svg")),
        ]);
        for (i, glyph) in effects.iter().enumerate() {
            glyph.validate().unwrap();
            assert!(!effects[..i].contains(glyph));
        }
        for id in [
            WIDTH,
            RADIUS,
            EFFECT_RECT,
            SOLID_MASK,
            SERIAL_RADIUS,
            STEP,
            OPACITY,
            SIDES,
            ARROW,
            CALLOUT,
            ANGLE,
            GLOW,
            ONLY_MARKS,
            SIZE,
            FONT,
            CELL,
            STRENGTH,
            SMOOTH,
            CONSTRAIN,
            RATIO,
            SHAPE,
        ] {
            icon(id).unwrap().validate().unwrap();
        }
        for index in 0..=2 {
            shape_icon(index).validate().unwrap();
            shape_button_icon(index).validate().unwrap();
        }
    }
}

pub(in crate::desktop::edit_properties) fn shape_button_icon(index: usize) -> neuro_mini_ui::Icon {
    use neuro_mini_ui::Icon;
    // Matches primary Shape tool button: 28x28 square button with centered shape + bottom-right corner dropdown caret.
    match index {
        1 => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6"><rect x="1.5" y="2.5" width="19" height="15" rx="4.5" /><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        2 => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6"><ellipse cx="11" cy="10" rx="9.5" ry="7.5" /><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        _ => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6"><rect x="1.5" y="2.5" width="19" height="15" /><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
    }
}

pub(super) fn shape_dropdown(index: usize) -> Field {
    Field {
        id: SHAPE,
        label: crate::ui_text::text("tool-shape"),
        icon: Some(shape_button_icon(index)),
        kind: Kind::Action {
            value: String::new(),
            active: false,
            width: 28,
        },
    }
}
pub(super) fn number(id: u16, label: &'static str, value: f32, min: i32, max: i32) -> Field {
    field(
        id,
        label,
        Kind::Number {
            value: (value.round() as i32).clamp(min, max),
            min,
            max,
            suffix: match id {
                OPACITY | SPOT_DENSITY | LENS_ZOOM => "%",
                SPOT_BLUR => "px",
                _ => "",
            },
        },
    )
}
pub(super) fn action(id: u16, label: &'static str, value: &str, active: bool) -> Field {
    if matches!(id, FONT | DASH | SHAPE) {
        return field(
            id,
            label,
            Kind::Dropdown {
                value: value.into(),
                width: match id {
                    FONT => 110,
                    SHAPE => 56,
                    _ => 46,
                },
            },
        );
    }
    field(
        id,
        label,
        Kind::Action {
            value: value.into(),
            active,
            width: match id {
                FONT => 110,
                SOLID_COLOR => 84,
                DASH => 46,
                _ => 28,
            },
        },
    )
}
pub(super) fn color(
    id: u16,
    label: &'static str,
    c: Option<Color>,
    alpha: f32,
    stroke: bool,
) -> Field {
    let rgb = if alpha == 0.0 {
        None
    } else {
        c.map(|Color(r, g, b)| ((r as u32) << 16) | ((g as u32) << 8) | b as u32)
    };
    field(id, label, Kind::Color { rgb, stroke })
}
