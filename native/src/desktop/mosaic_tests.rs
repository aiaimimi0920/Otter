//! Real WIC output verifies tile seams/inverse-rotation clipping, without user-image reads.
use super::effect_preview_tests::render_layers;
use super::*;
use crate::desktop::canvas::Canvas;
use crate::editor::Tool;

#[test]
fn pixelate_green_brush_and_rectangle_match_png_and_never_sample_solid_content() {
    use crate::stroke_style::{Color, MosaicMode};
    let _apartment = Apartment::new().unwrap();
    for rect in [false, true] {
        let mut protected = None;
        for secret in [0u8, 255] {
            let pixels = (0..64 * 64)
                .flat_map(|i| {
                    let (x, y) = (i % 64, i / 64);
                    if (14..20).contains(&x) && (26..32).contains(&y) {
                        [secret, 0, secret, 255]
                    } else {
                        [10, if x % 2 == 0 { 120 } else { 220 }, 30, 255]
                    }
                })
                .collect::<Vec<_>>();
            let image = Image {
                width: 64,
                height: 64,
                pixels: pixels.into(),
            };
            let mut c = Canvas::new(Some(image.clone())).unwrap();
            c.viewport = Viewport {
                origin: Point::default(),
                scale: 1.,
            };
            c.editor
                .set_style(c.editor.style().with_solid_mask(Some(Color(0, 0, 0))));
            c.editor
                .begin(Tool::Mosaic, Point { x: 13., y: 25. })
                .unwrap();
            c.editor.mark_effect_rect().unwrap();
            c.editor.extend(Point { x: 21., y: 33. }).unwrap();
            assert!(c.editor.commit());
            c.editor.set_style(
                c.editor
                    .style()
                    .with_solid_mask(None)
                    .with_width(20.)
                    .unwrap(),
            );
            c.editor
                .begin(
                    Tool::Mosaic,
                    Point {
                        x: 6.,
                        y: if rect { 20. } else { 30. },
                    },
                )
                .unwrap();
            if rect {
                c.editor.mark_effect_rect().unwrap();
            }
            c.editor
                .extend(Point {
                    x: 56.,
                    y: if rect { 40. } else { 30. },
                })
                .unwrap();
            assert!(c.editor.commit());
            let png = decode_png(encode(&image, &c.editor).unwrap());
            let preview = render_layers(&c, false, true);
            assert_eq!(&preview[..], &png.pixels[..]);
            let pixel = |x: usize| (30 * 64 + x) * 4;
            assert_eq!(&preview[pixel(37)..pixel(38)], &[10, 170, 30, 255]);
            if let Some(previous) = &protected {
                assert_eq!(&preview, previous);
            }
            protected = Some(preview);
            assert!(c.editor.restyle(
                1,
                c.editor.style().with_mosaic_mode(MosaicMode::PrivacyGrid)
            ));
            let grid = decode_png(encode(&image, &c.editor).unwrap());
            let expected = crate::mosaic::generate(64, 64, 12., Point::default()).unwrap();
            assert_eq!(
                &grid.pixels[pixel(37)..pixel(38)],
                &expected[pixel(37)..pixel(38)]
            );
        }
    }
}

fn image() -> Image {
    Image {
        width: 520,
        height: 64,
        pixels: vec![0; 520 * 64 * 4].into(),
    }
}
fn long_path() -> Editor {
    let mut editor = Editor::default();
    editor.set_style(
        editor
            .style()
            .with_width(20.0)
            .unwrap()
            .with_mosaic_mode(crate::stroke_style::MosaicMode::PrivacyGrid),
    );
    editor
        .begin(
            Tool::Mosaic,
            Point {
                x: -900_000.0,
                y: 32.0,
            },
        )
        .unwrap();
    editor
        .extend(Point {
            x: 900_520.0,
            y: 32.0,
        })
        .unwrap();
    assert!(editor.commit());
    editor
}
#[test]
fn mosaic_cell_is_per_stroke_and_restyle_has_exact_undo() {
    let _apartment = Apartment::new().unwrap();
    let image = image();
    let mut editor = long_path();
    let initial = tests::decode_png(encode(&image, &editor).unwrap());
    let revision = editor.revision();
    assert!(editor.style().with_mosaic_cell(1).is_none());
    assert!(editor.style().with_mosaic_cell(65).is_none());
    editor.set_style(editor.style().with_mosaic_cell(24).unwrap());
    assert_eq!(editor.revision(), revision);
    assert_eq!(editor.elements()[0].mosaic_cell, 12.0);
    assert_eq!(
        tests::decode_png(encode(&image, &editor).unwrap()).pixels,
        initial.pixels
    );
    assert!(editor.restyle(0, editor.style()));
    assert_eq!(editor.elements()[0].mosaic_cell, 24.0);
    let changed = tests::decode_png(encode(&image, &editor).unwrap());
    assert_ne!(changed.pixels, initial.pixels);
    assert!(editor.undo());
    assert_eq!(editor.elements()[0].mosaic_cell, 12.0);
    assert_eq!(
        tests::decode_png(encode(&image, &editor).unwrap()).pixels,
        initial.pixels
    );
    assert!(editor.redo());
    assert_eq!(
        tests::decode_png(encode(&image, &editor).unwrap()).pixels,
        changed.pixels
    );
}

#[test]
fn huge_path_renders_visible_coverage_without_tile_seams() {
    let _apartment = Apartment::new().unwrap();
    let image = image();
    let output = tests::decode_png(encode(&image, &long_path()).unwrap());
    let pattern = crate::mosaic::generate(520, 64, 12.0, Point::default()).unwrap();
    for y in 25..39 {
        for x in 0..520 {
            let i = (y * 520 + x) * 4;
            assert_eq!(
                &output.pixels[i..i + 4],
                &pattern[i..i + 4],
                "pixel {x},{y}"
            );
        }
    }
    assert_eq!(output.pixels[3], 0);
}
#[test]
fn inverse_rotation_preserves_visible_part_of_huge_path() {
    let _apartment = Apartment::new().unwrap();
    let image = image();
    let mut editor = long_path();
    editor.rotate(0, 90.0).unwrap();
    let output = tests::decode_png(encode(&image, &editor).unwrap());
    for y in 0..64 {
        for x in 254..266 {
            assert_eq!(output.pixels[(y * 520 + x) * 4 + 3], 255, "pixel {x},{y}");
        }
    }
    assert_eq!(output.pixels[(32 * 520 + 30) * 4 + 3], 0);
}
