//! Integration tests for Spotlight depth-of-field background blur UI, selection, D2D export, and session reopen.
use super::*;
use crate::{
    desktop::{
        edit_properties::{apply, fields, SHAPE, SPOT_BLUR, SPOT_DENSITY},
        export,
        image::Image,
    },
    display_language::DisplayLanguage,
    editor::Tool,
    viewport::Point,
};

fn checkerboard_image(width: u32, height: u32) -> Image {
    let mut bytes = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let idx = (y as usize * width as usize + x as usize) * 4;
            let px = if ((x + y) & 1) == 0 {
                [20, 40, 230, 255]
            } else {
                [230, 210, 30, 255]
            };
            bytes[idx..idx + 4].copy_from_slice(&px);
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

fn make_canvas_with_blur(image: &Image, blur_px: u8) -> Canvas {
    let mut c = Canvas::new(Some(image.clone())).unwrap();
    c.pinned = true;
    c.viewport.origin = Point::default();
    c.editor
        .begin(Tool::SpotRounded, Point { x: 14.0, y: 14.0 })
        .unwrap();
    c.editor.extend(Point { x: 54.0, y: 54.0 }).unwrap();
    assert!(c.editor.commit());
    c.editor
        .begin(Tool::SpotEllipse, Point { x: 38.0, y: 30.0 })
        .unwrap();
    c.editor.extend(Point { x: 82.0, y: 74.0 }).unwrap();
    assert!(c.editor.commit());
    c.editor.set_spotlight_percent(0).unwrap();
    if blur_px > 0 {
        let layers = c.editor.layers().unwrap();
        let img =
            BlurImage::prepare_spotlight(&layers.base, layers.size, blur_px.into(), None, || false)
                .unwrap();
        assert!(c.editor.set_spotlight_blur(blur_px, Some(img)).unwrap());
    }
    c
}

#[test]
fn spotlight_secondary_bar_exposes_zero_dim_blur_and_preserves_zero_hole_selection() {
    let before = crate::ui_text::current_language();
    for lang in [DisplayLanguage::English, DisplayLanguage::SimplifiedChinese] {
        crate::ui_text::set_language(lang);
        for key in ["tool-spot-blur", "beautify-bg-adaptive"] {
            let text = crate::ui_text::text(key);
            assert!(!text.is_empty() && text != key, "missing {key} in {lang:?}");
        }
    }
    crate::ui_text::set_language(before);

    let mut c = Canvas::new(Some(checkerboard_image(64, 64))).unwrap();
    c.pinned = true;
    c.viewport.origin = Point::default();
    c.select_tool(Tool::SpotRect);
    let list = fields::fields_for(&c, HWND::default());
    assert_eq!(
        list.iter().map(|f| f.id).collect::<Vec<_>>(),
        vec![SHAPE, SPOT_DENSITY, SPOT_BLUR]
    );
    let density = list.iter().find(|f| f.id == SPOT_DENSITY).unwrap();
    assert!(matches!(
        density.kind,
        neuro_mini_ui::PropertyKind::Number {
            min: 0,
            max: 90,
            suffix: "%",
            ..
        }
    ));
    let blur_field = list.iter().find(|f| f.id == SPOT_BLUR).unwrap();
    assert!(matches!(
        blur_field.kind,
        neuro_mini_ui::PropertyKind::Number {
            min: 0,
            max: 48,
            suffix: "px",
            ..
        }
    ));
    blur_field.icon.as_ref().unwrap().validate().unwrap();

    unsafe {
        apply::value(&mut c, SPOT_DENSITY, Some("0")).unwrap();
    }
    assert_eq!(c.editor.spotlight_percent(), 0);
    assert_eq!(c.editor.spotlight_blur_px(), 0);

    assert!(c.pointer_down(Point { x: 12.0, y: 12.0 }));
    assert!(c.pointer_move(Point { x: 44.0, y: 44.0 }));
    assert!(c.pointer_up(Point { x: 44.0, y: 44.0 }));
    assert_eq!(c.editor.elements().len(), 1);

    c.select_tool(Tool::Select);
    assert!(c.pointer_down(Point { x: 24.0, y: 24.0 }));
    assert_eq!(c.selected_index(), Some(0));
    assert!(c.pointer_move(Point { x: 30.0, y: 28.0 }));
    assert!(c.pointer_up(Point { x: 30.0, y: 28.0 }));
    assert_eq!(c.editor.elements()[0].points[0], Point { x: 18.0, y: 16.0 });
    assert!(c.editor.undo());
    assert_eq!(c.editor.elements()[0].points[0], Point { x: 12.0, y: 12.0 });
}

#[test]
fn overlapping_spotlight_holes_blur_outside_without_white_wash_and_survive_reopen_export() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    let image = checkerboard_image(96, 96);
    let c = make_canvas_with_blur(&image, 12);
    let style = export::style::Snapshot::default();
    let direct = export::decode_png(style.encoded_png(&image, &c.editor, 1.0).unwrap().to_vec());

    for (x, y) in [(26, 26), (44, 44), (66, 52)] {
        assert_eq!(
            pixel(&direct, x, y),
            pixel(&image, x, y),
            "inside spotlight hole ({x},{y}) must stay pixel-exact"
        );
    }

    let mut min_r = 255u8;
    let mut max_r = 0u8;
    let mut sum_rgb = [0u64; 3];
    let mut count = 0u64;
    for y in 0..10 {
        for x in 0..10 {
            let p = pixel(&direct, x, y);
            assert_eq!(p[3], 255, "opaque source at ({x},{y})");
            min_r = min_r.min(p[2]);
            max_r = max_r.max(p[2]);
            sum_rgb[0] += u64::from(p[2]);
            sum_rgb[1] += u64::from(p[1]);
            sum_rgb[2] += u64::from(p[0]);
            count += 1;
        }
    }
    assert!(
        max_r.saturating_sub(min_r) < 35,
        "outside checkerboard should be strongly blurred: min_r={min_r}, max_r={max_r}"
    );
    let mean_r = sum_rgb[0] / count;
    let mean_g = sum_rgb[1] / count;
    let mean_b = sum_rgb[2] / count;
    for (x, y) in [
        (0, 95),
        (95, 0),
        (95, 95),
        (48, 0),
        (0, 48),
        (95, 48),
        (48, 95),
    ] {
        let p = pixel(&direct, x, y);
        assert_eq!(p[3], 255);
        assert!(
            (118..=138).contains(&p[2]),
            "sharp edge at ({x},{y}): {p:?}"
        );
    }
    assert!(
        (118..=138).contains(&mean_r)
            && (118..=134).contains(&mean_g)
            && (118..=134).contains(&mean_b),
        "spotlight blur must not add 8% white fog wash: mean=({mean_r},{mean_g},{mean_b})"
    );

    let encoded = crate::session_vector_write::encode(&c.editor, None, |_| unreachable!()).unwrap();
    let raw =
        serde_json::value::RawValue::from_string(String::from_utf8(encoded).unwrap()).unwrap();
    let reopened = crate::session_vectors::restore(Some(&raw)).unwrap().editor;
    assert_eq!(reopened.spotlight_percent(), 0);
    assert_eq!(reopened.spotlight_blur_px(), 12);
    assert!(reopened.spotlight_blur_image().is_none());

    let from_reopen =
        export::decode_png(style.encoded_png(&image, &reopened, 1.0).unwrap().to_vec());
    assert_eq!(from_reopen.pixels, direct.pixels);
    let Err(error) = style.drag_png(&image, &reopened, 1.0, &Default::default(), &true.into())
    else {
        panic!("cancelled export must not hydrate or encode");
    };
    assert_eq!(error.code(), windows::Win32::Foundation::E_ABORT);
}

#[test]
fn spotlight_dim_stacks_over_blur_and_undo_restores_clear_blur() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    let image = checkerboard_image(96, 96);
    let mut c = make_canvas_with_blur(&image, 12);
    let style = export::style::Snapshot::default();
    let blur_only = export::decode_png(style.encoded_png(&image, &c.editor, 1.0).unwrap().to_vec());

    c.editor.set_spotlight_percent(50).unwrap();
    let blur_and_dim =
        export::decode_png(style.encoded_png(&image, &c.editor, 1.0).unwrap().to_vec());
    assert_eq!(pixel(&blur_and_dim, 44, 44), pixel(&image, 44, 44));
    assert!(
        pixel(&blur_and_dim, 5, 5)[2] < pixel(&blur_only, 5, 5)[2].saturating_sub(40),
        "dim overlay must darken blurred outer background"
    );

    assert!(c.editor.set_spotlight_blur(0, None).unwrap());
    assert!(c.editor.spotlight_blur_image().is_none());
    assert!(c.editor.undo());
    assert_eq!(c.editor.spotlight_blur_px(), 12);
    assert!(c.editor.spotlight_blur_image().is_some());
}

#[test]
fn spotlight_export_preserves_erased_and_partial_coverage_outside_the_holes() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    // Exceed the whole-texture cutoff to exercise tiles as well as coverage.
    let mut image = checkerboard_image(2052, 96);
    let mut pixels = image.pixels.to_vec();
    pixels[0..4].fill(0);
    pixels[4..8].copy_from_slice(&[30, 50, 80, 128]);
    image.pixels = pixels.into();
    let c = make_canvas_with_blur(&image, 12);
    let direct = export::decode_png(
        export::style::Snapshot::default()
            .encoded_png(&image, &c.editor, 1.0)
            .unwrap()
            .to_vec(),
    );
    assert_eq!(pixel(&direct, 0, 0), [0; 4]);
    assert_eq!(pixel(&direct, 1, 0)[3], 128);
    assert_eq!(pixel(&direct, 44, 44), pixel(&image, 44, 44));
    for x in [511, 512, 513, 2047, 2048, 2051] {
        assert_eq!(
            pixel(&direct, x, 0),
            [125, 125, 130, 255],
            "tile sample {x}"
        );
    }
}
