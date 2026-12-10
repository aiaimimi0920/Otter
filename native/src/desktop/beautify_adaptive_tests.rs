//! Integration tests for Beautify Frame first-slot adaptive frosted backdrop UI and pixel composition.
use super::*;
use crate::desktop::{
    export::source_resolution::beautify::{compose_scaled, Settings},
    image::Image,
};
use std::sync::atomic::AtomicBool;

fn solid_image(width: u32, height: u32, bgra: [u8; 4]) -> Image {
    Image {
        width,
        height,
        pixels: bgra.repeat(width as usize * height as usize).into(),
    }
}

fn quadrant_image(width: u32, height: u32) -> Image {
    let mut bytes = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let bgra = match (x < width / 2, y < height / 2) {
                (true, true) => [20, 20, 235, 255],
                (false, true) => [25, 220, 25, 255],
                (true, false) => [235, 40, 20, 255],
                (false, false) => [20, 225, 235, 255],
            };
            let idx = (y as usize * width as usize + x as usize) * 4;
            bytes[idx..idx + 4].copy_from_slice(&bgra);
        }
    }
    Image {
        width,
        height,
        pixels: bytes.into(),
    }
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let idx = (y as usize * image.width as usize + x as usize) * 4;
    image.pixels[idx..idx + 4].try_into().unwrap()
}

fn adaptive_settings(padding: u32, shadow: bool) -> Settings {
    Settings::read(&serde_json::json!({
        "beautify": {
            "enabled": true,
            "backgroundId": "adaptive",
            "padding": padding,
            "cornerRadius": 0,
            "shadow": shadow,
        }
    }))
    .unwrap()
    .unwrap()
}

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

    let adaptive = adaptive_settings(24, true);
    assert!(adaptive.adaptive);
    assert!(!adaptive.transparent);
    let sunset = Settings::read(&serde_json::json!({
        "beautify": {"enabled": true, "backgroundId": "sunset"}
    }))
    .unwrap()
    .unwrap();
    assert!(!sunset.adaptive);
}

#[test]
fn adaptive_beautify_export_diffuses_quadrant_colors_and_preserves_inner_image_exact() {
    let inner = quadrant_image(80, 60);
    let settings = adaptive_settings(24, false);
    let out = compose_scaled(&inner, &settings, 1.0, &AtomicBool::new(false)).unwrap();
    assert_eq!((out.width, out.height), (128, 108));

    let tl = pixel(&out, 4, 4);
    let tr = pixel(&out, out.width - 5, 4);
    let bl = pixel(&out, 4, out.height - 5);
    let br = pixel(&out, out.width - 5, out.height - 5);
    assert!(
        tl[2] > tl[1].saturating_add(40) && tl[2] > tl[0].saturating_add(40),
        "tl={tl:?}"
    );
    assert!(
        tr[1] > tr[2].saturating_add(40) && tr[1] > tr[0].saturating_add(40),
        "tr={tr:?}"
    );
    assert!(
        bl[0] > bl[2].saturating_add(40) && bl[0] > bl[1].saturating_add(40),
        "bl={bl:?}"
    );
    assert!(
        br[2] > br[0].saturating_add(40) && br[1] > br[0].saturating_add(40),
        "br={br:?}"
    );

    for y in 0..inner.height {
        for x in 0..inner.width {
            assert_eq!(
                pixel(&out, x + 24, y + 24),
                pixel(&inner, x, y),
                "inner image pixel ({x},{y}) must stay 1:1 crisp"
            );
        }
    }
}

#[test]
fn adaptive_beautify_export_enforces_guardrails_shadow_and_cancellation() {
    let black = solid_image(48, 48, [0, 0, 0, 255]);
    let white = solid_image(48, 48, [255, 255, 255, 255]);
    let no_shadow = adaptive_settings(20, false);

    let dark_out = compose_scaled(&black, &no_shadow, 1.0, &AtomicBool::new(false)).unwrap();
    let dark_corner = pixel(&dark_out, 3, 3);
    assert!(
        dark_corner[..3].iter().all(|&c| (21..=40).contains(&c)) && dark_corner[3] == 255,
        "pure-black adaptive border violated floor: {dark_corner:?}"
    );

    let light_out = compose_scaled(&white, &no_shadow, 1.0, &AtomicBool::new(false)).unwrap();
    let light_corner = pixel(&light_out, 3, 3);
    assert!(
        light_corner[..3].iter().all(|&c| (220..=238).contains(&c)) && light_corner[3] == 255,
        "pure-white adaptive border violated ceiling: {light_corner:?}"
    );

    let with_shadow = adaptive_settings(20, true);
    let shadowed = compose_scaled(&white, &with_shadow, 1.0, &AtomicBool::new(false)).unwrap();
    let top_mid = pixel(&shadowed, shadowed.width / 2, 12)[0];
    let bot_mid = pixel(&shadowed, shadowed.width / 2, shadowed.height - 12)[0];
    assert!(
        bot_mid < top_mid,
        "shadow must darken below card: top={top_mid} bot={bot_mid}"
    );

    let Err(err) = compose_scaled(&white, &no_shadow, 1.0, &AtomicBool::new(true)) else {
        panic!("expected cancelled adaptive beautify export to fail with E_ABORT");
    };
    assert_eq!(err.code(), windows::Win32::Foundation::E_ABORT);
}
