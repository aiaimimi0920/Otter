//! The first panel swatch selects the adaptive frame without overlapping ratio controls.
use super::*;

#[test]
fn beautify_panel_places_adaptive_first_with_zero_control_id_collision() {
    assert_eq!(BACKGROUNDS.len(), 10);
    assert_eq!(BACKGROUNDS[0], "adaptive");
    assert_eq!(BACKGROUNDS[1], "sunset");
    assert_eq!(BACKGROUNDS[8], "transparent");
    assert_eq!(BACKGROUNDS[9], "custom");
    assert!(BG_BASE + BACKGROUNDS.len() as i32 - 1 < RATIO_BASE);

    let mut controls = Controls {
        enabled: true,
        ..Controls::default()
    };
    assert_eq!(controls.background, 0);
    assert!(matches!(
        controls.style_for(BG_BASE),
        Some(Style::AdaptiveSwatch { active: true })
    ));
    assert!(!controls.is_custom_bg());

    controls.background = 1;
    assert!(matches!(
        controls.style_for(BG_BASE),
        Some(Style::AdaptiveSwatch { active: false })
    ));
    controls.background = 9;
    assert!(controls.is_custom_bg());
    assert!(matches!(
        controls.style_for(BG_BASE + 9),
        Some(Style::Pill { active: true })
    ));

    let adaptive = Settings::read(&serde_json::json!({
        "beautify": {"enabled": true, "backgroundId": "adaptive", "padding": 24,
                     "cornerRadius": 0, "shadow": true}
    }))
    .unwrap()
    .unwrap();
    assert!(adaptive.adaptive);
    assert!(!adaptive.transparent);
    let sunset = Settings::read(&serde_json::json!({
        "beautify": {"enabled": true, "backgroundId": "sunset"}
    }))
    .unwrap()
    .unwrap();
    assert!(!sunset.adaptive);
}
