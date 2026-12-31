use super::*;
use crate::native_ocr_scene::{sample_block_colors, sample_rect_colors};
use crate::native_ocr_text::LineBox;

const GREEN: Rgb = [0, 161, 59];
const GRAY: Rgb = [133, 135, 136];
const WHITE: Rgb = [255; 3];

fn bgra([r, g, b]: Rgb) -> [u8; 4] {
    [b, g, r, 255]
}

#[test]
fn original_strokes_survive_low_contrast_and_subpixel_fringes() {
    let line = LineBox {
        text: "示例".into(),
        left: 3.,
        top: 2.,
        width: 30.,
        height: 16.,
        words: Vec::new(),
    };
    for (name, paper, ink, fringe) in [
        ("green link", WHITE, GREEN, [90, 161, 59]),
        ("caption", [243, 245, 247], GRAY, [193, 154, 136]),
        ("button", GREEN, WHITE, [214, 219, 59]),
    ] {
        let mut pixels = bgra(paper).repeat(36 * 20);
        for y in 3..17 {
            for x in (5..31).step_by(4) {
                let i = (y * 36 + x) * 4;
                pixels[i..i + 4].copy_from_slice(&bgra(ink));
                pixels[i + 4..i + 8].copy_from_slice(&bgra(fringe));
            }
        }
        let i = (3 * 36 + 5) * 4;
        pixels[i..i + 4].copy_from_slice(&bgra([0; 3]));
        assert_eq!(
            sample_rect_colors(36, 20, &pixels, [3., 2., 30., 16.]),
            (paper, ink),
            "{name}"
        );
        if ink == GRAY {
            assert_eq!(
                sample_block_colors(36, 20, &pixels, &line).1,
                "#06080d",
                "Surface contrast policy is not an image edit"
            );
        }
    }
}

#[test]
fn sampling_respects_premultiplied_alpha_and_image_bounds() {
    let rect = PixelRect {
        x: 0,
        y: 0,
        width: 3,
        height: 2,
    };
    let pixels = [32, 64, 96, 128].repeat(6);
    assert_eq!(sample(&pixels, 3, rect, WHITE), Some([191, 128, 64]));
    assert_eq!(sample(&[0; 24], 3, rect, WHITE), None);
    assert_eq!(sample(&pixels, 0, rect, WHITE), None);
    assert_eq!(sample(&pixels[..23], 3, rect, WHITE), None);
    assert_eq!(
        sample(
            &pixels,
            3,
            PixelRect {
                x: usize::MAX,
                ..rect
            },
            WHITE
        ),
        None
    );
}

fn edge(i: usize) -> Result<Option<f32>, ()> {
    Ok(Some((i * 10) as f32))
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn mixed_line_inherits_local_ink_for_insert_replacement_and_full_reflow() {
    let mut pixels = bgra(WHITE).repeat(40 * 12);
    for y in 1..11 {
        for x in 0..40 {
            if (2..=7).contains(&(x % 10)) {
                let i = (y * 40 + x) * 4;
                pixels[i..i + 4].copy_from_slice(&bgra(if x < 20 { GRAY } else { GREEN }));
            }
        }
    }
    let sample = |p: Range<usize>| {
        sample(
            &pixels,
            40,
            PixelRect {
                x: p.start,
                y: 0,
                width: p.len(),
                height: 12,
            },
            WHITE,
        )
    };
    let old = utf16("灰灰绿绿");
    for (name, new, band, expected) in [
        ("start", "新灰灰绿绿", 0..10, GRAY),
        ("gray insertion", "灰新灰绿绿", 10..20, GRAY),
        ("link insertion", "灰灰绿新绿", 30..40, GREEN),
        ("extend link", "灰灰绿绿新", 40..55, GREEN),
        ("replace gray", "灰新绿绿", 10..20, GRAY),
        ("replace first green", "灰灰新绿", 20..30, GREEN),
        ("replace with pair", "灰灰🦦绿", 20..40, GREEN),
    ] {
        let got = runs(&old, &utf16(new), &band, edge, edge, sample).unwrap();
        assert_eq!(got, [(band, expected)], "{name}");
    }
    let got = runs(&old, &utf16("灰新灰绿绿"), &(0..50), edge, edge, sample).unwrap();
    assert_eq!(got, [(0..30, GRAY), (30..50, GREEN)]);
    let got = runs(&old, &utf16("修改整行"), &(0..40), edge, edge, sample).unwrap();
    assert_eq!(got, [(0..20, GRAY), (20..40, GREEN)]);
    let got = runs(
        &utf16("灰 绿"),
        &utf16("灰 新绿"),
        &(20..30),
        edge,
        edge,
        sample,
    )
    .unwrap();
    assert_eq!(got, [(20..30, GREEN)]);
}

#[test]
fn palette_work_is_limited_to_required_source_cells_and_bounded_paint_runs() {
    let old = utf16("灰灰绿绿");
    let count = std::cell::Cell::new(0);
    let measure = |_| {
        count.set(count.get() + 1);
        Some(GREEN)
    };
    assert!(runs(&old, &old, &(0..40), edge, edge, measure)
        .unwrap()
        .is_empty());
    assert_eq!(count.get(), 0);
    let got = runs(
        &old,
        &utf16("灰灰绿绿添加好多"),
        &(40..80),
        edge,
        edge,
        measure,
    )
    .unwrap();
    assert_eq!(got, [(40..80, GREEN)]);
    assert_eq!(
        count.get(),
        1,
        "all appended characters share the caret color"
    );

    let got = runs(&[65; 80], &[66; 80], &(0..800), edge, edge, |p| {
        Some(if p.start / 10 % 2 == 0 { GRAY } else { GREEN })
    })
    .unwrap();
    assert_eq!(got.len(), MAX_RUNS);
    assert_eq!(got.last().unwrap().0.end, 800);
}
