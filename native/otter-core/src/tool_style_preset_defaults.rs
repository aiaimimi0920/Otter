//! Stock presets establish family-specific defaults without writing a profile on first use.
use super::*;

impl Default for ToolStylePresets {
    fn default() -> Self {
        let paint = |i| Paint::capture(StrokeStyle::default().with_color(COLORS[i]));
        Self(Banks {
            stroke_and_shape: std::array::from_fn(|i| Geometry {
                paint: paint(i),
                width: [3., 3., 2., 5.][i],
                radius: 0.,
                dash: if i == 2 {
                    DashPattern::Dash
                } else {
                    DashPattern::Solid
                },
                opacity: 1.,
                glow: false,
                arrow_mode: false,
                smoothing: 0,
            }),
            callout_and_serial: std::array::from_fn(|i| CalloutSerial {
                bubble: Paint {
                    color: Color(247, 248, 239),
                    fill: Some(Color(24, 24, 27)),
                    ..paint(i)
                },
                leader_color: COLORS[i],
                leader_alpha: 1.,
                radius: 6.,
                curved_callout: i == 2,
                serial_style: Paint {
                    fill: Some(Color(24, 24, 27)),
                    ..paint(i)
                },
                serial_radius: [14., 14., 14., 20.][i],
            }),
            text: std::array::from_fn(|i| Text {
                // Opt-in contrast preset; never recolor a draft or an existing profile.
                paint: if i == 3 {
                    Paint {
                        color: Color(255, 255, 255),
                        fill: Some(Color(24, 24, 27)),
                        ..paint(i)
                    }
                } else {
                    paint(i)
                },
                radius: 0.,
                box_style: None,
                font_size: [16., 16., 16., 24.][i],
                bold: i == 3,
                align_h: 0,
                align_v: 0,
            }),
            redact: std::array::from_fn(|i| Redact {
                solid_redact: i == 3,
                solid_color: COLORS[i],
                blur_strength: [8., 12., 16., 24.][i],
                effect_rect: i == 3,
                width: [16., 28., 36., 48.][i],
            }),
        })
    }
}

#[cfg(test)]
mod tool_style_presets_tests {
    use super::*;
    const FAMILIES: [PresetFamily; 4] = [
        PresetFamily::StrokeAndShape,
        PresetFamily::CalloutAndSerial,
        PresetFamily::Text,
        PresetFamily::Redact,
    ];
    #[test]
    fn seed_round_trip_preserves_four_distinct_slots_per_family() {
        let seeds = ToolStylePresets::default();
        let encoded = serde_json::to_vec(&seeds).unwrap();
        let StylePresetSlot::Text(contrast) = seeds.slot(PresetFamily::Text, 3) else {
            unreachable!()
        };
        assert_eq!(contrast.paint.color, Color(255, 255, 255));
        assert_eq!(contrast.paint.fill, Some(Color(24, 24, 27)));
        assert_eq!(
            serde_json::from_slice::<ToolStylePresets>(&encoded).unwrap(),
            seeds
        );
        for family in FAMILIES {
            for i in 0..SLOT_COUNT {
                for j in 0..i {
                    assert_ne!(seeds.slot(family, i), seeds.slot(family, j));
                }
            }
        }
    }
    #[test]
    fn replacing_and_resetting_one_slot_leaves_every_other_slot_intact() {
        let seeds = ToolStylePresets::default();
        let mut saved = seeds;
        let family = PresetFamily::StrokeAndShape;
        let StylePresetSlot::Geometry(mut custom) = seeds.slot(family, 0) else {
            unreachable!()
        };
        custom.width = 78.;
        custom.paint.color = Color(1, 2, 3);
        assert!(saved.overwrite(1, StylePresetSlot::Geometry(custom)));
        for bank in FAMILIES {
            for i in 0..SLOT_COUNT {
                assert_eq!(
                    saved.slot(bank, i) == seeds.slot(bank, i),
                    (bank, i) != (family, 1)
                );
            }
        }
        assert!(saved.overwrite(1, seeds.slot(family, 1)));
        assert_eq!(saved, seeds);
    }
    #[test]
    fn invalid_deserialization_cannot_reach_editor() {
        let seed = serde_json::to_value(ToolStylePresets::default()).unwrap();
        for (family, field, bad) in [
            ("strokeAndShape", "width", serde_json::json!(-1)),
            ("strokeAndShape", "smoothing", serde_json::json!(101)),
            ("calloutAndSerial", "serialRadius", serde_json::json!(1000)),
            ("text", "boxStyle", serde_json::json!([20, 11, 0])),
            ("text", "alignV", serde_json::json!(3)),
            ("redact", "blurStrength", serde_json::json!(65)),
            ("redact", "unknown", serde_json::json!(false)),
        ] {
            let mut data = seed.clone();
            data[family][0][field] = bad;
            assert!(
                serde_json::from_value::<ToolStylePresets>(data).is_err(),
                "{family}.{field}"
            );
        }
        let mut fewer = seed;
        fewer["text"].as_array_mut().unwrap().pop();
        assert!(serde_json::from_value::<ToolStylePresets>(fewer).is_err());
    }
}
