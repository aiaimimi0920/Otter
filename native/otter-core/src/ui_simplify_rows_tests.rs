//! List-row contracts: shape ownership, heading rhythm and genuine table rules.
use super::*;
use crate::magic_inpaint::composite_patch;

const SIZE: (u32, u32) = (300, 96);
fn rect(x: usize, y: usize, width: usize, height: usize) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}
fn word(r: PixelRect) -> OcrWordBox {
    OcrWordBox {
        rect: r,
        text_height: r.height as u32,
    }
}
fn fill(buf: &mut [u8], r: PixelRect, value: u8) {
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            let i = (y * 300 + x) * 4;
            buf[i..i + 3].fill(value);
        }
    }
}

fn run(
    buf: &[u8],
    scope: SimplifyScope,
    grain: u8,
    words: &[OcrWordBox],
) -> (Vec<Placeholder>, Vec<u8>) {
    let target = match scope {
        SimplifyScope::Region => rect(4, 4, 292, 86),
        SimplifyScope::InvertFocus => rect(8, 52, 108, 29),
    };
    let source = Pixels::from(buf.to_vec());
    let result = simplify(
        &source,
        SIZE,
        target,
        scope,
        SimplifyPalette::Auto,
        grain,
        words,
        || false,
    )
    .unwrap();
    let compose = |patches: &[InpaintPatch]| {
        let mut out = buf.to_vec();
        for patch in patches {
            composite_patch(&mut out, 300, patch);
        }
        out
    };
    let out = compose(&result.patches);
    let replay = render_placeholders(&source, SIZE, target, scope, &result.placeholders).unwrap();
    assert!(out == compose(&replay), "{scope:?} grain={grain} replay");
    for (i, (before, after)) in buf.chunks_exact(4).zip(out.chunks_exact(4)).enumerate() {
        let inside = (target.x..target.right()).contains(&(i % 300))
            && (target.y..target.bottom()).contains(&(i / 300));
        if inside == (scope == SimplifyScope::InvertFocus) {
            assert_eq!(before, after, "protected pixel {i}");
        }
    }
    (result.placeholders, out)
}

#[test]
fn real_icon_and_short_label_keep_separate_footprints() {
    // 48x30 BGRA crops, containing only a public UI symbol and one adjacent glyph.
    for (name, pixels, bounds, glyph) in [
        (
            "question",
            include_bytes!("../../tests/fixtures/simplify-question.bgra"),
            rect(3, 5, 42, 20),
            37,
        ),
        (
            "announcement",
            include_bytes!("../../tests/fixtures/simplify-announcement.bgra"),
            rect(3, 5, 42, 20),
            37,
        ),
        (
            "category",
            include_bytes!("../../tests/fixtures/simplify-category.bgra"),
            rect(2, 5, 43, 20),
            11,
        ),
    ] {
        let mut buf = pixels[..4].repeat(300 * 96);
        for (y, line) in pixels.chunks_exact(48 * 4).enumerate() {
            let at = ((y + 16) * 300 + 16) * 4;
            buf[at..at + line.len()].copy_from_slice(line);
        }
        let mut fg: Vec<_> = buf
            .chunks_exact(4)
            .map(|p| (0..3).any(|i| p[i].abs_diff(pixels[i]) > 30))
            .collect();
        let input = word(rect(
            bounds.x + 16,
            bounds.y + 16,
            bounds.width,
            bounds.height,
        ));
        let mut words = vec![input];
        let (icons, _) = super::shapes::take_icons(
            &buf,
            300,
            rect(0, 0, 300, 96),
            &vec![false; 300 * 96],
            &mut fg,
            &mut words,
            &|| false,
        )
        .unwrap();
        let regions: Vec<_> = icons.iter().map(|i| i.rect).collect();
        assert_eq!(regions.len(), 1, "{name}: {regions:?}");
        assert_eq!(words.len(), 1, "{name}");
        let label = words[0].rect;
        assert!((label.x..label.right()).contains(&(glyph + 16)), "{name}");
        assert!(
            label.x >= regions[0].right() || label.right() <= regions[0].x,
            "{name}: {label:?} {regions:?}"
        );
        for grain in 1..=3 {
            let (items, _) = run(&buf, SimplifyScope::Region, grain, &[input]);
            assert_eq!(items.len(), 2, "{name} {grain}: {items:?}");
            let bar = items
                .iter()
                .find(|p| matches!(p.kind, PlaceholderKind::BodyBar | PlaceholderKind::TitleBar))
                .unwrap()
                .rect;
            let kind = if name == "question" {
                PlaceholderKind::Circle
            } else {
                PlaceholderKind::RoundedRect
            };
            let icon = items.iter().find(|p| p.kind == kind).unwrap().rect;
            assert!(
                (bar.x..bar.right()).contains(&(glyph + 16)),
                "{name} {grain}"
            );
            assert!(
                bar.right() < icon.x || bar.x > icon.right(),
                "{name} {grain}: {items:?}"
            );
        }
    }
}

#[test]
fn multicolour_faces_and_thin_rings_keep_one_disk_each_even_with_crossing_ocr() {
    for paper in [255u8, 18] {
        let mut buf = [paper, paper, paper, 255].repeat(300 * 96);
        for (idx, x) in [131, 169, 207, 245].into_iter().enumerate() {
            for v in 0..32i32 {
                for u in 0..32i32 {
                    let d = (2 * u - 31).pow(2) + (2 * v - 31).pow(2);
                    if idx != 0 && (d > 1024 || (idx == 2 && d < 880)) {
                        continue;
                    }
                    let val = if u < 17 && v < 21 { 78 } else { 175 };
                    fill(&mut buf, rect(x + u as usize, 14 + v as usize, 1, 1), val);
                }
            }
        }
        fill(&mut buf, rect(214, 26, 16, 9), 122);
        fill(&mut buf, rect(14, 60, 40, 11), 97);
        let words = [word(rect(139, 23, 11, 10)), word(rect(170, 24, 65, 15))];
        for grain in 1..=3 {
            for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
                let (items, out) = run(&buf, scope, grain, &words);
                let row: Vec<_> = items.iter().filter(|p| p.rect.y < 50).collect();
                assert_eq!(row.len(), 4, "{paper} {grain} {scope:?} {items:?}");
                for (idx, p) in row.iter().enumerate() {
                    assert_eq!(p.kind, PlaceholderKind::Circle);
                    assert_eq!(p.rect, rect(131 + 38 * idx, 14, 32, 32));
                    for y in 14..46 {
                        for x in p.rect.x..p.rect.right() {
                            let i = (y * 300 + x) * 4;
                            let reference = i - 38 * idx * 4;
                            assert_eq!(
                                &out[i..i + 4],
                                &out[reference..reference + 4],
                                "face {idx} at {x},{y}"
                            );
                        }
                    }
                }
                assert_ne!(out[(30 * 300 + 147) * 4], paper);
                assert_eq!(out[(14 * 300 + 131) * 4], paper);
            }
        }
    }
}

#[test]
fn aligned_heading_erases_fringe_and_pin_stem_without_joining_across_column_rule() {
    for paper in [255u8, 18] {
        let mut buf = [paper, paper, paper, 255].repeat(300 * 96);
        let ink = 255 - paper;
        let fringe = if paper == 255 { 175 } else { 100 };
        fill(&mut buf, rect(12, 20, 14, 14), ink);
        fill(&mut buf, rect(18, 36, 2, 6), ink);
        fill(&mut buf, rect(45, 17, 3, 25), ink);
        fill(&mut buf, rect(44, 17, 1, 25), fringe);
        fill(&mut buf, rect(121, 22, 2, 15), ink);
        fill(&mut buf, rect(204, 10, 1, 75), fringe);
        let words = [
            rect(44, 17, 61, 25),
            rect(121, 20, 75, 20),
            rect(212, 17, 58, 24),
        ]
        .map(word);
        for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
            let (items, out) = run(&buf, scope, 2, &words);
            assert_eq!(items.len(), 3, "{paper} {scope:?} {items:?}");
            let bar = items.iter().find(|p| p.rect.x == 44).unwrap();
            assert_eq!(bar.rect.right(), 196);
            assert_eq!(bar.kind, PlaceholderKind::TitleBar);
            for x in 52..185 {
                assert_eq!(out[(29 * 300 + x) * 4], bar.fill[2]);
            }
            for y in 10..85 {
                assert_eq!(out[(y * 300 + 204) * 4], fringe);
            }
            for y in 17..42 {
                assert_ne!(out[(y * 300 + 44) * 4], fringe);
            }
            assert_eq!(out[(17 * 300 + 45) * 4], paper, "top leading");
            assert_eq!(out[(41 * 300 + 18) * 4], paper, "pin tail");
            let (fine, _) = run(&buf, scope, 1, &words);
            assert!(fine.iter().any(|p| p.rect.right() == 105), "{fine:?}");
        }
    }
}

#[test]
fn no_ocr_recovers_terminal_punctuation_but_leaves_a_freestanding_rule() {
    let mut buf = vec![255; 300 * 96 * 4];
    for x in (20..118).step_by(6) {
        fill(&mut buf, rect(x, 18, 2, 24), 32);
        // Give each glyph a crossbar; a freestanding 24px stem is a rule.
        fill(&mut buf, rect(x - 1, 25, 4, 2), 32);
    }
    fill(&mut buf, rect(124, 20, 4, 14), 32);
    fill(&mut buf, rect(124, 36, 4, 4), 32);
    fill(&mut buf, rect(24, 67, 24, 1), 32);
    let (items, out) = run(&buf, SimplifyScope::Region, 2, &[]);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].rect.right(), 128);
    for y in 20..40 {
        assert_ne!(out[(y * 300 + 126) * 4], 32, "terminal mark row {y}");
    }
    for x in 24..48 {
        assert_eq!(out[(67 * 300 + x) * 4], 32);
    }
}

#[test]
fn short_separator_between_contrasting_panels_is_not_a_glyph_fringe() {
    let mut buf = vec![255; 300 * 96 * 4];
    fill(&mut buf, rect(0, 0, 80, 96), 38);
    fill(&mut buf, rect(80, 30, 1, 25), 146);
    let region = rect(4, 4, 292, 86);
    let mask = stage1::detect_dividers(&buf, (300, 96), region);
    for y in 30..55 {
        assert!(mask[(y - 4) * 292 + 76], "row {y}");
    }
}

#[test]
fn auto_keeps_link_runs_distinct_and_joins_compact_label_counters() {
    let mut buf = vec![255; 300 * 96 * 4];
    let words = [
        rect(14, 12, 60, 22),
        rect(88, 12, 52, 22),
        rect(152, 12, 53, 22),
        rect(134, 56, 22, 22),
        rect(166, 56, 52, 22),
    ]
    .map(word);
    for (i, w) in words.iter().enumerate() {
        for x in (w.rect.x..w.rect.right()).step_by(6) {
            for y in w.rect.y + 2..w.rect.bottom() - 2 {
                let at = (y * 300 + x) * 4;
                let bgr = if i == 1 || i == 2 {
                    [235, 128, 4]
                } else {
                    [40; 3]
                };
                buf[at..at + 3].copy_from_slice(&bgr);
            }
        }
    }
    for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
        let (items, _) = run(&buf, scope, 2, &words);
        let bar = |x| {
            items
                .iter()
                .find(|p| p.rect.x == x)
                .unwrap_or_else(|| panic!("missing x={x} {items:?}"))
        };
        assert_eq!(bar(14).rect.right(), 74);
        assert_eq!(bar(88).rect.right(), 205);
        assert!(bar(88).fill[2] > bar(88).fill[0] + 45);
        assert_eq!(bar(134).rect.right(), 218);
        assert_eq!(bar(134).fill, bar(14).fill);
    }
}

#[test]
fn centred_cells_gain_consistent_width_only_over_clear_paper() {
    let words = [
        rect(131, 9, 38, 14),
        rect(147, 32, 6, 14),
        rect(133, 53, 34, 14),
        rect(145, 74, 10, 14),
    ]
    .map(word);
    for paper in [255u8, 18] {
        let mut buf = [paper, paper, paper, 255].repeat(300 * 96);
        fill(&mut buf, rect(139, 65, 1, 28), 123);
        for scope in [SimplifyScope::Region, SimplifyScope::InvertFocus] {
            let (items, out) = run(&buf, scope, 2, &words);
            let cell = |y| items.iter().find(|p| p.rect.y == y).unwrap();
            for y in [9, 32, 53] {
                assert_eq!(cell(y).rect, rect(131, y, 38, 14), "{items:?}");
                assert_eq!(out[((y + 7) * 300 + 135) * 4], cell(y).fill[2]);
            }
            assert_eq!(cell(74).rect, words[3].rect);
            assert_eq!(out[(80 * 300 + 139) * 4], 123);
        }
    }
}

#[test]
fn repeated_value_columns_share_a_row_but_do_not_expand_into_focus() {
    let words = [
        rect(96, 9, 36, 14),
        rect(111, 32, 6, 14),
        rect(111, 56, 6, 14),
        rect(183, 11, 34, 14),
        rect(184, 33, 32, 14),
        rect(185, 56, 30, 14),
    ]
    .map(word);
    let buf = vec![255; 300 * 96 * 4];
    let (items, _) = run(&buf, SimplifyScope::InvertFocus, 2, &words);
    let mut boxes: Vec<_> = items.iter().map(|p| p.rect).collect();
    boxes.sort_unstable_by_key(|r| (r.x, r.y));
    assert_eq!(
        boxes,
        [
            rect(96, 9, 36, 16),
            rect(96, 32, 36, 15),
            words[2].rect,
            rect(183, 9, 34, 16),
            rect(183, 32, 34, 15),
            rect(183, 56, 34, 14)
        ]
    );
}

#[test]
fn marker_rail_unifies_heading_indents_without_bridging_a_vertical_rule() {
    for separator in [false, true] {
        let mut buf = vec![255; 300 * 96 * 4];
        for y in [12, 55] {
            fill(&mut buf, rect(12, y, 14, 14), 55);
            fill(&mut buf, rect(18, y + 16, 2, 6), 55);
        }
        if separator {
            fill(&mut buf, rect(39, 46, 1, 42), 120);
        }
        let words = [word(rect(33, 11, 100, 24)), word(rect(47, 54, 102, 24))];
        let (items, _) = run(&buf, SimplifyScope::Region, 2, &words);
        let title = items.iter().find(|p| p.rect.right() == 149).unwrap();
        assert_eq!(title.rect.x, if separator { 47 } else { 33 }, "{items:?}");
    }
}

#[test]
fn accent_sampling_ignores_opposite_fringes_and_preserves_fixed_palettes() {
    let r = rect(32, 12, 72, 16);
    let mut buf = vec![255; 300 * 96 * 4];
    for x in r.x..r.right() {
        let bgr = if x % 2 == 0 {
            [170, 90, 10]
        } else {
            [10, 90, 170]
        };
        for y in r.y..r.bottom() {
            let i = (y * 300 + x) * 4;
            buf[i..i + 3].copy_from_slice(&bgr);
        }
    }
    assert_eq!(tones::accent(&buf, 300, r, [255; 3]), None);
    let src = Pixels::from(vec![255; 300 * 96 * 4]);
    let layout = |rgb, palette| {
        stage3_4::layout_and_style(
            &src,
            (300, 96),
            rect(0, 0, 300, 96),
            &vec![false; 300 * 96],
            vec![stage2::RawElement {
                rect: r,
                kind: PlaceholderKind::BodyBar,
                dominant_rgb: rgb,
            }],
            palette,
            None,
        )[0]
        .fill
    };
    for palette in SimplifyPalette::ALL {
        assert_eq!(
            layout(Some([18, 118, 238]), palette) != layout(None, palette),
            palette == SimplifyPalette::Auto,
            "{palette:?}"
        );
    }
}
