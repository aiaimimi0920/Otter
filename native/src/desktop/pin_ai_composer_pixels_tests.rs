//! Exercise the same tool row used by the popup, without opening the native EDIT.
use super::*;
use crate::{desktop::pin_ai_spatial::composer::layout::hit_test_composer, software_dib::Bitmap};
use neuro_mini_ui::theme::Preference;

#[test]
fn composer_presets_keep_icon_slots_tooltips_stepper_limits_and_submit_pixels() {
    for mode in [Preference::Light, Preference::Dark] {
        skin::test_mode(mode);
        for dpi in [96, 144] {
            let base = compute_composer_layout(&[], PresetFlow::None, dpi);
            for (preset, key) in [
                (PresetFlow::None, "pin-ai-flow-none"),
                (PresetFlow::SplitLayers { count: 2 }, "pin-ai-flow-split"),
                (PresetFlow::SplitLayers { count: 6 }, "pin-ai-flow-split"),
                (PresetFlow::ExtractAndFill, "pin-ai-flow-fill"),
                (PresetFlow::ExtractSubject, "pin-ai-flow-extract"),
                (PresetFlow::MaskRedraw, "pin-ai-flow-mask"),
            ] {
                let case = format!("{mode:?} @ {dpi} {preset:?}");
                let lay = compute_composer_layout(&[], preset, dpi);
                assert_eq!((lay.width, lay.height), (base.width, base.height), "{case}");
                assert_eq!(
                    ComposerHit::FlowMenu.tooltip(preset, false),
                    ui_text::text(key),
                    "{case}"
                );
                for (hit, r, original) in [
                    (ComposerHit::PlusMenu, lay.plus_btn, base.plus_btn),
                    (ComposerHit::FlowMenu, lay.flow_btn, base.flow_btn),
                    (ComposerHit::Submit, lay.submit_btn, base.submit_btn),
                ] {
                    assert_eq!(r, original, "{case}");
                    let size = dip_px(28, dpi);
                    assert_eq!((r.right - r.left, r.bottom - r.top), (size, size), "{case}");
                    assert_eq!(
                        hit_test_composer(
                            &lay,
                            POINT {
                                x: r.left,
                                y: r.top
                            }
                        ),
                        Some(hit),
                        "{case}"
                    );
                }
                if let PresetFlow::SplitLayers { count } = preset {
                    let (pill, minus, plus) = lay.stepper_box.unwrap();
                    assert!(lay.flow_btn.right < pill.left && pill.right < lay.submit_btn.left);
                    for (hit, r, enabled) in [
                        (ComposerHit::LayerMinus, minus, count > 2),
                        (ComposerHit::LayerPlus, plus, count < 6),
                    ] {
                        assert_eq!(
                            hit_test_composer(
                                &lay,
                                POINT {
                                    x: r.left,
                                    y: r.top
                                }
                            ),
                            Some(hit),
                            "{case}"
                        );
                        assert_eq!(hit.enabled(preset, true), enabled, "{case}");
                    }
                } else {
                    assert!(lay.stepper_box.is_none(), "{case}");
                }
                let client = RECT {
                    right: lay.width,
                    bottom: lay.height,
                    ..Default::default()
                };
                let dib = Bitmap::new(D2D_SIZE_U {
                    width: lay.width as u32,
                    height: lay.height as u32,
                })
                .unwrap();
                unsafe {
                    chrome::frame(
                        dib.dc(),
                        client,
                        dpi,
                        |rt, b| {
                            paint_tools(rt, b, &lay, preset, None, None, false, dpi as f32 / 96.0)
                        },
                        |_| {},
                    )
                    .unwrap();
                    GdiFlush().ok().unwrap();
                    let fill = |r: RECT| {
                        GetPixel(dib.dc(), (r.left + r.right) / 2, r.top + dip_px(4, dpi))
                    };
                    let enabled = preset != PresetFlow::None;
                    let send = skin::face(Face::Primary, enabled, false, false, false);
                    assert_eq!(fill(lay.submit_btn), gdi_rgb(send.fill), "{case} send");
                    let flow =
                        skin::face(Face::Segment { selected: true }, true, false, false, false);
                    assert_eq!(
                        fill(lay.flow_btn),
                        gdi_rgb(if enabled { flow.fill } else { skin::panel() }),
                        "{case} flow"
                    );
                }
            }
        }
    }
}
