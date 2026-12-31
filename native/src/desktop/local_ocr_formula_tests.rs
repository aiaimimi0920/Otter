//! Exercise the actual sanitized Surface and both ends of a pointer gesture.
use super::*;
use crate::desktop::extension_visuals::{Outcome, Views};
use otter_core::{
    native_ocr_scene,
    native_ocr_text::{
        join_line_words_with_spans, to_attachment_payload, LineBox, OcrDocument, WordBox,
    },
};
use serde_json::Value;

fn line(tokens: &[(&str, u32, u32, u32, u32)]) -> LineBox {
    let (text, spans) = join_line_words_with_spans(&tokens.iter().map(|t| t.0).collect::<Vec<_>>());
    let words: Vec<_> = tokens
        .iter()
        .zip(spans)
        .map(|(&(_, l, t, w, h), span)| {
            let (byte_start, byte_end) = span.unwrap();
            WordBox {
                byte_start,
                byte_end,
                left: l.into(),
                top: t.into(),
                width: w.into(),
                height: h.into(),
            }
        })
        .collect();
    otter_media::local_ocr_formula::fixture_line(text, words)
}

fn doc(lines: Vec<LineBox>) -> OcrDocument {
    OcrDocument {
        source_width: 815,
        source_height: 300,
        full_text: lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        lines,
    }
}

fn views(scene: &Value) -> Views {
    Views::prepare(
        vec![crate::extension_visual::local_ocr(scene, 5).unwrap()],
        [815., 300.],
    )
    .unwrap()
}

fn selected(v: &Views, p: [f32; 2], q: [f32; 2]) -> String {
    let hit = v
        .hit(p)
        .unwrap_or_else(|| panic!("missing formula at {p:?}"));
    assert!(v.ocr_formula(&hit), "non-formula at {p:?}");
    assert!(v.begin(p, false).unwrap());
    if p != q {
        assert!(v
            .update([(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5])
            .unwrap());
    }
    assert!(matches!(
        v.finish(q, Default::default()).unwrap(),
        Outcome::Selected
    ));
    assert!(v.ocr_formula_selected());
    let (text, rects) = v.ocr_selection().unwrap().unwrap();
    assert_eq!(rects.len(), 1, "{p:?} to {q:?}");
    assert_eq!(v.ocr_fragments().unwrap().len(), 1);
    let items = unsafe {
        crate::desktop::context_menu::selection::selection_items(&text, v.ocr_formula_selected())
            .unwrap()
    };
    assert_eq!([items[0].command, items[1].command], [0x61a4, 0x61a5]);
    text
}

fn check_regions(scene: &Value, v: &Views, regions: &[[f32; 4]]) {
    let count = scene["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|block| {
            block["children"][0]["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("ocr-formula-"))
        })
        .count();
    assert_eq!(count, regions.len());
    for &[l, t, r, b] in regions {
        let y = (t + b) * 0.5;
        let clicked = selected(v, [l + 2., y], [l + 2., y]);
        assert!(!clicked.is_empty());
        assert_eq!(selected(v, [r - 2., y], [l + 2., y]), clicked);
        let rect = v.ocr_selection().unwrap().unwrap().1[0];
        let edges = [rect.left, rect.top, rect.right, rect.bottom];
        for (got, want) in edges.into_iter().zip([l, t, r, b]) {
            assert!((got - want).abs() <= 2., "{edges:?} vs {:?}", [l, t, r, b]);
        }
    }
}

#[test]
fn offline_ocr_formula_list_recovers_unread_equations_and_preserves_prose() {
    // Keep the user's image local. The row geometry and merge tests also
    // run without this opt-in WinRT replay on the developer's machine.
    let Some(path) = std::env::var_os("OTTER_TEST_MATH_LIST_PNG") else {
        return;
    };
    let image = {
        let _sta = crate::desktop::Apartment::new().unwrap();
        crate::image_decode::Image::open(std::path::Path::new(&path)).unwrap()
    };
    assert_eq!((image.width, image.height), (831, 342));
    let (mut doc, scene, _) = super::super::run_unified_offline(
        image.width,
        image.height,
        &image.pixels,
        true,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let regions = [
        [60., 108., 243., 131.],
        [60., 147., 120., 171.],
        [60., 178., 339., 207.],
        [61., 214., 251., 240.],
        [61., 245., 312., 285.],
    ];
    let check = |scene: &Value| {
        let v = Views::prepare(
            vec![crate::extension_visual::local_ocr(scene, 5).unwrap()],
            [831., 342.],
        )
        .unwrap();
        check_regions(scene, &v, &regions);
        let expected = [
            "ax² + bx + c = 0",
            "a ≠ 0",
            "x = (−b ± √(b² − 4ac)) / 2a",
            "Δ = b² − 4ac ≥ 0",
            r"f(x) = \frac{1}{σ√(2π)} e^{−(x−μ)² / 2σ²}",
        ];
        for ([x, y, _, _], text) in regions.into_iter().zip(expected) {
            assert_eq!(selected(&v, [x + 6., y + 10.], [x + 6., y + 10.]), text);
        }
        assert_eq!(selected(&v, [158., 280.], [169., 251.]), expected[4]);
        v
    };
    let v = check(&scene);
    for p in [[41., 40.], [180., 81.], [180., 315.]] {
        assert!(!v.ocr_formula(&v.hit(p).unwrap()));
    }
    // Exercise the pixel path independently of language-pack changes.
    doc.lines.clear();
    doc.full_text.clear();
    let before = to_attachment_payload(&doc);
    check(&selection_scene(&doc, &image.pixels));
    assert_eq!(to_attachment_payload(&doc), before);
}

#[test]
fn offline_ocr_formula_table_keeps_status_cells_out_of_drag_selection() {
    // Two adjacent variables share ink columns. Exercise the no-transcript
    // path even on CI where the private screenshot is unavailable.
    let a = [
        ".####.", "#...##", "....##", ".#####", "##..##", "##..##", ".###.#",
    ];
    let equal = ["###########", "...........", "...........", "###########"];
    let mut pixels = vec![255; 815 * 300 * 4];
    for (x, y, rows) in [
        (3, 5, &a[..]),
        (9, 5, &a),
        (20, 7, &equal),
        (44, 5, &a),
        (210, 5, &a),
    ] {
        for (dy, row) in rows.iter().enumerate() {
            for (dx, c) in row.bytes().enumerate() {
                if c == b'#' {
                    let p = ((y + dy) * 815 + x + dx) * 4;
                    pixels[p..p + 3].fill(0);
                }
            }
        }
    }
    let scene = selection_scene(&doc(vec![]), &pixels);
    let v = views(&scene);
    assert_eq!(selected(&v, [4., 8.], [53., 8.]), "aa = a");
    assert_eq!(selected(&v, [49., 8.], [2., 8.]), "aa = a");
    assert!(v.hit([212., 8.]).is_none());

    let Some(path) = std::env::var_os("OTTER_TEST_MATH_TABLE_PNG") else {
        return;
    };
    let image = {
        let _sta = crate::desktop::Apartment::new().unwrap();
        crate::image_decode::Image::open(std::path::Path::new(&path)).unwrap()
    };
    assert_eq!((image.width, image.height), (636, 372));
    let scan = |prefer_zh| {
        super::super::run_unified_offline(
            image.width,
            image.height,
            &image.pixels,
            prefer_zh,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap()
    };
    let (raw, scene, _) = scan(true);
    let blank = OcrDocument {
        lines: vec![],
        full_text: String::new(),
        ..raw
    };
    for scene in [scene, scan(false).1, selection_scene(&blank, &image.pixels)] {
        let v = Views::prepare(
            vec![crate::extension_visual::local_ocr(&scene, 5).unwrap()],
            [636., 372.],
        )
        .unwrap();
        for (y, r, expected) in [
            (86., 169., "ax² + bx + c = 0"),
            (147., 62., "a ≠ 0"),
            (207., 252., "x = (−b ± √(b² − 4ac)) / 2a"),
            (268., 176., "Δ = b² − 4ac ≥ 0"),
            (331., 229., r"f(x) = \frac{1}{σ√(2π)} e^{−(x−μ)² / 2σ²}"),
        ] {
            let (p, q) = ([14., y], [r, y]);
            assert_eq!(selected(&v, p, q), expected);
            assert_eq!(selected(&v, q, p), expected);
            assert_eq!(selected(&v, [7., y], [r + 7., y]), expected);
            assert!(!v.hit([479., y]).is_some_and(|hit| v.ocr_formula(&hit)));
        }
    }
}

#[test]
fn offline_ocr_formula_separates_conditions_without_splitting_unread_operators() {
    let d = doc(vec![line(&[
        ("公式", 10, 20, 30, 18),
        ("m2", 50, 20, 22, 18),
        ("+", 78, 24, 10, 10),
        ("n", 95, 25, 12, 11),
        ("=", 110, 28, 12, 4),
        ("1", 127, 23, 10, 15),
        ("（", 158, 20, 6, 18),
        ("n", 165, 24, 10, 12),
        ("错", 179, 24, 10, 9),
        ("0", 194, 23, 10, 14),
        ("）", 206, 20, 6, 18),
        ("后文", 240, 20, 36, 18),
        ("y=", 289, 20, 26, 18),
        ("p", 321, 23, 10, 13),
        ("±", 335, 20, 10, 16),
        ("d2", 371, 20, 22, 18),
        ("/", 421, 20, 8, 18),
        ("a", 433, 23, 10, 12),
    ])]);
    let before = to_attachment_payload(&d);
    for (bg, ink) in [(20u8, 246u8), (255, 0)] {
        let mut pixels = [bg, bg, bg, 255].repeat(815 * 300);
        // Two lost glyphs leave larger OCR gaps than the real gutter.
        for x in (350..365).chain(398..416) {
            let k = (26 * 815 + x) * 4;
            pixels[k..k + 3].fill(ink);
        }
        let scene = selection_scene(&d, &pixels);
        let v = views(&scene);
        check_regions(
            &scene,
            &v,
            &[
                [50., 20., 137., 38.],
                [158., 20., 212., 38.],
                [289., 20., 443., 38.],
            ],
        );
        for x in [22., 255.] {
            assert!(!v.ocr_formula(&v.hit([x, 29.]).unwrap()));
        }
        assert_eq!(before, to_attachment_payload(&d));
    }

    // Optional local WinRT replay; check selection geometry, not the engine's
    // transcription of superscripts, Greek letters or relation symbols.
    if let Some(path) = std::env::var_os("OTTER_TEST_PAPER_PNG") {
        let image = {
            let _sta = crate::desktop::Apartment::new().unwrap();
            crate::image_decode::Image::open(std::path::Path::new(&path)).unwrap()
        };
        assert_eq!((image.width, image.height), (925, 503));
        let (_, scene, _) = super::super::run_unified_offline(
            image.width,
            image.height,
            &image.pixels,
            true,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let v = Views::prepare(
            vec![crate::extension_visual::local_ocr(&scene, 5).unwrap()],
            [925., 503.],
        )
        .unwrap();
        check_regions(
            &scene,
            &v,
            &[
                [258., 185., 383., 202.],
                [404., 188., 459., 205.],
                [604., 185., 823., 206.],
                [150., 215., 279., 232.],
                [319., 285., 609., 334.],
            ],
        );
        for p in [[90., 195.], [520., 195.], [315., 226.], [110., 394.]] {
            assert!(!v.ocr_formula(&v.hit(p).unwrap()), "prose at {p:?}");
        }
        for (point, expected) in [
            ([268., 195.], "ax² + bx + c = 0"),
            ([413., 195.], "(a ≠ 0)"),
            ([684., 195.], "x = (−b ± √(b² − 4ac)) / 2a"),
            ([234., 226.], "Δ = b² − 4ac ≥ 0"),
            ([430., 293.], r"f(x) = \frac{1}{σ√(2π)} e^{−(x−μ)² / 2σ²}"),
        ] {
            assert_eq!(selected(&v, point, point), expected, "{point:?}");
        }
    }
}

#[test]
fn offline_ocr_formula_inline_fragments_preserve_prose_links_and_edit_ids() {
    let d = doc(vec![
        line(&[
            ("版本", 12, 23, 35, 16),
            ("Win", 53, 23, 32, 16),
            ("11", 96, 23, 18, 16),
        ]),
        line(&[
            ("当判别式", 14, 109, 71, 17),
            ("^", 94, 112, 10, 12),
            ("=", 109, 117, 12, 4),
            ("b2", 126, 107, 17, 17),
        ]),
        line(&[
            ("_", 149, 118, 11, 1),
            ("4ac", 166, 112, 26, 12),
            ("0", 214, 112, 9, 12),
            ("存在实数解", 233, 109, 107, 18),
        ]),
        line(&[("https://site.example/a?a=1", 14, 278, 344, 19)]),
    ]);
    let before = to_attachment_payload(&d);
    let scene = selection_scene(&d, &[]);
    assert_eq!(before, to_attachment_payload(&d));
    let runs = scene["children"].as_array().unwrap();
    let text: Vec<_> = runs
        .iter()
        .map(|r| r["children"][0]["props"]["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        text,
        [
            "版本Win 11",
            "当判别式",
            "^ = b2 _ 4ac 0",
            "存在实数解",
            "https://site.example/a?a=1"
        ]
    );
    let v = views(&scene);
    for (p, q) in [
        ([109., 118.], [109., 118.]),
        ([95., 117.], [220., 117.]),
        ([221., 117.], [95., 117.]),
    ] {
        assert_eq!(selected(&v, p, q), text[2]);
    }
    for (row, p) in [[55., 28.], [47., 117.], [257., 117.], [115., 288.]]
        .into_iter()
        .enumerate()
    {
        let hit = v.hit(p).unwrap();
        assert_eq!(v.ocr_row(&hit), Some(row));
        assert!(!v.ocr_formula(&hit));
    }
    let mut changed = d.clone();
    changed.lines[0].text = "更新版本".into();
    let mut edited = native_ocr_scene::selection_scene(815, 300, changed.lines.iter().enumerate());
    retain_unedited(&mut edited, &scene, [1, 2, 3]);
    assert_eq!(
        edited["children"][0]["children"][0]["props"]["text"],
        "更新版本"
    );
    assert_eq!(
        selected(&views(&edited), [95., 117.], [220., 117.]),
        text[2]
    );
    // A single edited or masked source invalidates the entire merged run,
    // including both adjacent bits of prose on the affected source lines.
    changed.lines[2].text = "替换".into();
    for masked in [false, true] {
        let mut now = native_ocr_scene::selection_scene(
            815,
            300,
            changed
                .lines
                .iter()
                .enumerate()
                .filter(|(i, _)| !masked || *i != 2),
        );
        let before = now.clone();
        retain_unedited(
            &mut now,
            &scene,
            [1, 3].into_iter().chain(masked.then_some(2)),
        );
        assert_eq!(now, before);
    }
}

#[test]
fn offline_ocr_formula_display_fraction_is_one_hit_in_both_polarities() {
    let d = doc(vec![
        line(&[("1", 369, 177, 10, 15)]),
        line(&[
            ("x", 429, 182, 32, 22),
            ("2", 497, 182, 7, 10),
            ("/", 508, 186, 10, 18),
            ("2", 523, 182, 29, 18),
        ]),
        line(&[("2", 375, 211, 11, 15), ("丌", 387, 215, 14, 11)]),
    ]);
    for (bg, ink) in [(20u8, 246u8), (255, 0)] {
        let mut pixels = [bg, bg, bg, 255].repeat(815 * 300);
        for (x, y, w, h) in [
            (263, 191, 42, 25),
            (314, 198, 17, 2),
            (344, 215, 11, 11),
            (361, 202, 25, 2),
            (370, 207, 34, 2),
            (415, 197, 12, 13),
            (429, 183, 123, 12),
        ] {
            for j in y..y + h {
                for i in x..x + w {
                    let k = (j * 815 + i) * 4;
                    pixels[k..k + 3].fill(ink);
                }
            }
        }
        let v = views(&selection_scene(&d, &pixels));
        for (p, q) in [
            ([264., 201.], [264., 201.]),
            ([373., 181.], [383., 222.]),
            ([550., 191.], [264., 201.]),
        ] {
            assert_eq!(selected(&v, p, q), "1 x 2 / 2 2丌");
        }
        assert!(v.hit([180., 205.]).is_none());
    }
    // An opt-in, local-only replay of the 815×300 OCR regression. The image
    // is never bundled, written to disk, sent to a plugin, or copied out.
    if let Some(path) = std::env::var_os("OTTER_TEST_FORMULA_PNG") {
        let image = {
            let _sta = crate::desktop::Apartment::new().unwrap();
            crate::image_decode::Image::open(std::path::Path::new(&path)).unwrap()
        };
        assert_eq!((image.width, image.height), (815, 300));
        let (_, scene, _) = super::super::run_unified_offline(
            815,
            300,
            &image.pixels,
            true,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let v = views(&scene);
        let start = [20., 89.];
        let hit = v
            .hit(start)
            .expect("highlighted prose should be selectable");
        assert!(v.ocr_run(&hit) && !v.ocr_formula(&hit));
        assert!(v.begin(start, false).unwrap());
        assert!(matches!(
            v.finish([320., 112.], Default::default()).unwrap(),
            Outcome::Selected
        ));
        let (text, ranges) = v.ocr_selection().unwrap().unwrap();
        assert!(text.contains('\n') && ranges.len() >= 2, "{text:?}");
        assert!(v.ocr_formula_selected());
        for (p, q) in [
            ([204., 86.], [325., 86.]),
            ([350., 88.], [401., 88.]),
            ([605., 88.], [752., 89.]),
            ([95., 117.], [220., 117.]),
            ([264., 201.], [550., 191.]),
            ([373., 181.], [383., 222.]),
        ] {
            assert!(!selected(&v, p, q).is_empty());
        }
        assert!(!v.ocr_formula(&v.hit([43., 30.]).unwrap()));
        assert!(!v.ocr_formula(&v.hit([120., 286.]).unwrap()));
    }
}

#[test]
fn offline_ocr_formula_rejects_unrelated_numbers_and_full_width_dividers() {
    let d = doc(vec![
        line(&[("23", 97, 90, 22, 15)]),
        line(&[("29", 98, 120, 22, 15)]),
    ]);
    let mut pixels = vec![255; 815 * 300 * 4];
    for rule in [false, true] {
        if rule {
            pixels[815 * 112 * 4..815 * 113 * 4].fill(0);
        }
        let s = selection_scene(&d, &pixels);
        assert_eq!(s, native_ocr_scene::build_surface_scene(&d, &pixels));
    }
}
