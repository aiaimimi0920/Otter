//! Currently available pin settings; do not redraw original mainline SVGs, and derive natural image proportions from the actual displayed source.
use super::*;
fn icon(name: &str) -> neuro_mini_ui::Icon {
    neuro_mini_ui::Icon::svg(match name {
        "FlipX" => include_str!("../../assets/edit-strip/SettingsFlipX.svg"),
        "FlipY" => include_str!("../../assets/edit-strip/SettingsFlipY.svg"),
        "RotateLeft" => include_str!("../../assets/edit-strip/SettingsRotateLeft.svg"),
        "RotateRight" => include_str!("../../assets/edit-strip/SettingsRotateRight.svg"),
        "Fit" => include_str!("../../assets/edit-strip/SettingsFit.svg"),
        "PixelCrisp" => include_str!("../../assets/edit-strip/SettingsPixelCrisp.svg"),
        "PixelGrid" => include_str!("../../assets/edit-strip/SettingsPixelGrid.svg"),
        "Width" => include_str!("../../assets/edit-strip/SettingsWidth.svg"),
        "Height" => include_str!("../../assets/edit-strip/SettingsHeight.svg"),
        "Border" => include_str!("../../assets/edit-strip/SettingsBorder.svg"),
        "Radius" => include_str!("../../assets/edit-strip/SettingsRadius.svg"),
        _ => include_str!("../../assets/edit-strip/SettingsOpacity.svg"),
    })
}
#[cfg(test)]
fn fields(
    frame: PinRect,
    dpi: u32,
    opacity: f32,
    style: crate::pin_frame_style::Style,
    mirror: crate::editor::MirrorState,
) -> Vec<Field> {
    with_pixel_view(frame, dpi, opacity, style, mirror, Default::default())
}
pub(super) fn with_pixel_view(
    frame: PinRect,
    dpi: u32,
    opacity: f32,
    style: crate::pin_frame_style::Style,
    mirror: crate::editor::MirrorState,
    pixel_view: otter_core::pin_pixel_view::PixelViewConfig,
) -> Vec<Field> {
    let dimension = |id, label, name, pixels| {
        // A proportional resize can leave the short side below the ordinary input floor.
        let value = crate::desktop::pin_settings_geometry::logical(pixels, dpi).clamp(16, 8192);
        Field {
            id,
            label: crate::ui_text::text(label),
            icon: Some(icon(name)),
            kind: Kind::Number {
                value,
                min: value.min(32),
                max: 8192,
                suffix: "",
            },
        }
    };
    let action = |id, label, name| Field {
        id,
        label: crate::ui_text::text(label),
        icon: Some(icon(name)),
        kind: Kind::Action {
            value: String::new(),
            active: match id {
                FLIP_X => mirror.x,
                FLIP_Y => mirror.y,
                BORDER => style.border().is_some(),
                PIXEL_CRISP => pixel_view.crisp_upscale,
                PIXEL_GRID => pixel_view.show_grid,
                _ => false,
            },
            width: 36,
        },
    };
    vec![
        action(FLIP_X, "pin-flip-horizontal", "FlipX"),
        action(FLIP_Y, "pin-flip-vertical", "FlipY"),
        action(ROTATE_CCW, "pin-rotate-left", "RotateLeft"),
        action(ROTATE_CW, "pin-rotate-right", "RotateRight"),
        action(BORDER, "pin-border", "Border"),
        action(FIT, "pin-fit-frame", "Fit"),
        action(PIXEL_CRISP, "pin-pixel-crisp", "PixelCrisp"),
        action(PIXEL_GRID, "pin-pixel-grid", "PixelGrid"),
        dimension(WIDTH, "common-width", "Width", frame.width),
        dimension(HEIGHT, "pin-proportional-height", "Height", frame.height),
        Field {
            id: OPACITY,
            label: crate::ui_text::text("pin-opacity-percent"),
            icon: Some(icon("Opacity")),
            kind: Kind::Number {
                value: (opacity * 100.0).round() as i32,
                min: 0,
                max: 100,
                suffix: "%",
            },
        },
        Field {
            id: RADIUS,
            label: crate::ui_text::text("pin-corner-radius"),
            icon: Some(icon("Radius")),
            kind: Kind::Number {
                value: style.radius().round() as i32,
                min: 0,
                max: 128,
                suffix: "",
            },
        },
    ]
}
pub(super) fn image_size(state: &State, c: &super::super::canvas::Canvas) -> Option<(u32, u32)> {
    let display = state.resolved_display.borrow();
    let image = display
        .as_ref()
        .map(|f| &f.image)
        .or_else(|| {
            c.minified_source
                .as_ref()
                .filter(|s| s.matches(&c.editor))
                .map(|s| s.image())
        })
        .or(c.image.as_ref())?;
    Some((image.width, image.height))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opacity_uses_standalone_percent_while_width_and_radius_remain_plain_numbers() {
        let values = fields(
            PinRect {
                x: 0,
                y: 0,
                width: 100,
                height: 80,
            },
            96,
            0.5,
            Default::default(),
            Default::default(),
        );
        for (id, unit) in [(WIDTH, ""), (HEIGHT, ""), (OPACITY, "%"), (RADIUS, "")] {
            let value = values.iter().find(|f| f.id == id).unwrap();
            assert!(matches!(value.kind, Kind::Number { suffix, .. } if suffix == unit));
        }
    }
    #[test]
    fn mirror_pressed_is_per_axis_not_a_shared_label_state() {
        for (x, y) in [(false, false), (true, false), (false, true), (true, true)] {
            let values = fields(
                PinRect {
                    x: 0,
                    y: 0,
                    width: 40,
                    height: 20,
                },
                96,
                1.0,
                Default::default(),
                crate::editor::MirrorState { x, y },
            );
            for (id, expected) in [
                (FLIP_X, x),
                (FLIP_Y, y),
                (ROTATE_CCW, false),
                (ROTATE_CW, false),
                (BORDER, false),
                (FIT, false),
                (PIXEL_CRISP, false),
                (PIXEL_GRID, false),
            ] {
                let field = values.iter().find(|f| f.id == id).unwrap();
                field.icon.as_ref().unwrap().validate().unwrap();
                assert!(
                    matches!(field.kind, Kind::Action { active, width: 36, .. } if active == expected)
                );
            }
            assert!(matches!(
                values[9].kind,
                Kind::Number {
                    value: 20,
                    min: 20,
                    ..
                }
            ));
            assert_eq!(
                values.iter().map(|f| f.id).collect::<Vec<_>>(),
                [
                    FLIP_X,
                    FLIP_Y,
                    ROTATE_CCW,
                    ROTATE_CW,
                    BORDER,
                    FIT,
                    PIXEL_CRISP,
                    PIXEL_GRID,
                    WIDTH,
                    HEIGHT,
                    OPACITY,
                    RADIUS,
                ],
                "Loom-managed pin interaction must not add a local setting"
            );
        }
    }
}
