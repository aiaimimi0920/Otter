//! Independent white-background samples: the English recognizer drops Han rows,
//! while the Chinese recognizer splits the word “Otter” on these same pixels.
use super::*;
use crate::desktop::extension_visuals::{Outcome, Views};

#[test]
fn local_ocr_mixed_language_preserves_selectable_words_and_equations() {
    let languages = otter_media::native_ocr::available_languages();
    if !["en", "zh"].iter().all(|prefix| {
        languages
            .iter()
            .any(|s| s.split('-').next().unwrap().eq_ignore_ascii_case(prefix))
    }) {
        assert!(
            std::env::var_os("OTTER_REQUIRE_MIXED_OCR").is_none(),
            "missing en/zh packs: {languages:?}"
        );
        return;
    }
    let samples: &[(&[u8], &[(f32, f32, f32, &str, bool)])] = &[
        (
            include_bytes!("../../tests/fixtures/ocr-independent.png"),
            &[
                (40., 51., 148., "x + y = 5", true),
                (40., 131., 101., "b ≠ 3", true),
                (39., 216., 163., "春天来了", false),
                (40., 299., 242., "Otter selection", false),
            ],
        ),
        (
            include_bytes!("../../tests/fixtures/ocr-mixed.png"),
            &[
                (39., 40., 398., "春天来了Otter selection", false),
                (40., 110., 398., "Otter selection春天来了", false),
                (39., 180., 263., "你好Otter世界", false),
                (39., 249., 229., "普通中文测试", false),
                (42., 322., 321., "Native English text", false),
            ],
        ),
    ];
    for &(png, rows) in samples {
        let image = {
            let _sta = crate::desktop::Apartment::new().unwrap();
            crate::image_decode::Image::from_encoded(png).unwrap()
        };
        for zh in [false, true] {
            let (doc, scene, _) = run_unified_offline(
                image.width,
                image.height,
                &image.pixels,
                zh,
                &AtomicBool::new(false),
            )
            .unwrap();
            let v = Views::prepare(
                vec![crate::extension_visual::local_ocr(&scene, 5).unwrap()],
                [636., 372.],
            )
            .unwrap();
            for &(left, y, right, text, formula) in rows {
                if !formula {
                    assert_eq!(
                        doc.full_text.lines().filter(|&l| l == text).count(),
                        1,
                        "{zh} {text}: {:?}",
                        doc.full_text
                    );
                }
                for (start, end) in [(left, right), (right, left)] {
                    assert!(v.begin([start, y], false).unwrap(), "{zh} {text} {start}");
                    v.update([(start + end) / 2., y]).unwrap();
                    assert!(matches!(
                        v.finish([end, y], Default::default()).unwrap(),
                        Outcome::Selected
                    ));
                    assert_eq!(v.ocr_formula_selected(), formula, "{zh} {text}");
                    let (actual, rects) = v.ocr_selection().unwrap().unwrap();
                    assert_eq!(actual, text, "{zh} {start}");
                    assert!(!rects.is_empty());
                }
            }
        }
    }
}
