//! Deterministic two-pack regressions, including hosts without both WinRT packs.
use super::*;

fn line(top: f64, parts: &[(&str, u32, u32)]) -> LineBox {
    let (text, spans) = join_line_words_with_spans(&parts.iter().map(|t| t.0).collect::<Vec<_>>());
    let words: Vec<_> = parts
        .iter()
        .zip(spans)
        .map(|(&(_, x, w), span)| {
            let (byte_start, byte_end) = span.unwrap();
            WordBox {
                byte_start,
                byte_end,
                left: x.into(),
                top,
                width: w.into(),
                height: 20.,
            }
        })
        .collect();
    let left = words[0].left;
    let last = words.last().unwrap();
    LineBox {
        left,
        top,
        width: last.left + last.width - left,
        height: 20.,
        words,
        text,
    }
}

fn doc(lines: Vec<LineBox>) -> OcrDocument {
    OcrDocument {
        source_width: 500,
        source_height: 400,
        full_text: lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        lines,
    }
}

#[test]
fn native_ocr_mixed_preserves_latin_spans_and_inserts_missing_rows_once() {
    let latin = [("Otter", 60, 50), ("selection", 120, 90)];
    let split = [("Otte", 60, 40), ("r", 100, 10), ("selection", 120, 90)];
    let only = line(45., &[("春天来了", 10, 80)]);
    let en = doc(vec![line(10., &latin), line(80., &latin)]);
    let zh = doc(vec![
        line(10., &split),
        only.clone(),
        line(
            80.,
            &[
                ("中文", 10, 40),
                split[0],
                split[1],
                split[2],
                ("测试", 220, 40),
            ],
        ),
    ]);
    let expected = doc(vec![
        line(10., &latin),
        only,
        line(
            80.,
            &[("中文", 10, 40), latin[0], latin[1], ("测试", 220, 40)],
        ),
    ]);
    for (mut primary, other, chinese) in [(en.clone(), zh.clone(), false), (zh, en, true)] {
        merge(&mut primary, other, chinese);
        assert_eq!(primary, expected);
        assert_eq!(word(&primary.lines[2], &primary.lines[2].words[1]), "Otter");
    }
}

#[test]
fn native_ocr_mixed_preserves_disagreement_columns_and_unmapped_text() {
    let mut en = doc(vec![
        line(10., &[("Native", 10, 60)]),
        line(10., &[("text", 110, 40)]),
        line(80., &[("Hello", 10, 50)]),
    ]);
    let expected = en.clone();
    let retry = doc(vec![
        line(10., &[("中文", 10, 40), ("text", 110, 40)]),
        line(45., &[("一", 20, 20)]),
        line(80., &[("Hella", 10, 50), ("中文", 70, 40)]),
    ]);
    merge(&mut en, retry, false);
    assert_eq!(en, expected);
    assert!(bounded(&en));
    en.full_text.push_str("\nno geometry");
    assert!(!bounded(&en));
}
