//! Inspect the staged HGLOBAL payloads, without acquiring or changing the system clipboard.
use super::*;
use otter_core::structured_ocr_mathml::{word_html, Segment};

#[test]
fn formula_copy_publishes_both_formats_once_and_stops_on_sequence_change() {
    let hwnd = HWND::default();
    let html = word_html(&[
        Segment::Text("中文😀\n".into()),
        Segment::Formula {
            latex: "x^2".into(),
            mathml: None,
            display: false,
        },
    ]);
    let writes = capture_formula_copy(42, || {
        let sequence = formula_sequence();
        assert_eq!(sequence, 42);
        assert!(copy_formula(hwnd, sequence, "中文😀\n$x^2$", Some(&html), || true).unwrap());
        CAPTURE.with(|slot| assert!(slot.borrow().as_ref().unwrap().math.is_none()));
        assert_ne!(sequence, formula_sequence());
        assert!(!copy_formula(hwnd, sequence, "stale", None, || true).unwrap());
    });
    assert_eq!(writes, [("中文😀\r\n$x^2$".into(), Some(html))]);
}

#[test]
fn one_formula_adds_utf16_mathml_without_replacing_html_or_plain() {
    let xml = "<math><mtext>中文😄</mtext>\n<mi>α</mi></math>";
    let html = word_html(&[Segment::Formula {
        latex: r"\alpha".into(),
        mathml: Some(xml.into()),
        display: false,
    }]);
    let writes = capture_formula_copy(9, || {
        assert!(copy_formula(HWND::default(), 9, r"$\alpha$", Some(&html), || true).unwrap());
        CAPTURE.with(|slot| assert_eq!(slot.borrow().as_ref().unwrap().math.as_deref(), Some(xml)));
    });
    assert_eq!(writes, [(r"$\alpha$".into(), Some(html))]);
}

#[test]
fn revoked_or_invalid_formula_never_replaces_clipboard_even_at_post_clear_fence() {
    let writes = capture_formula_copy(8, || {
        let hwnd = HWND::default();
        for expected in [0, 7] {
            assert!(!copy_formula(hwnd, expected, "old", Some("html"), || true).unwrap());
        }
        let checks = std::cell::Cell::new(0);
        assert!(!copy_formula(hwnd, 8, "old", Some("html"), || {
            checks.set(checks.get() + 1);
            checks.get() == 1
        })
        .unwrap());
        assert_eq!(checks.get(), 2);
        for (text, html) in [("valid", "bad\0html"), ("bad\0text", "html")] {
            assert!(copy_formula(hwnd, 8, text, Some(html), || true).is_err());
        }
        assert_eq!(formula_sequence(), 8);
        assert!(copy_formula(hwnd, 8, "直接复制", None, || true).unwrap());
    });
    assert_eq!(writes, [("直接复制".into(), None)]);
}
