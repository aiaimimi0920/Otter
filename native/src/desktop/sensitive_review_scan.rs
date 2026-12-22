//! Classify borrowed OCR lines and locate word-level secret spans without ever retaining values.
use crate::viewport::Point;
use otter_core::sensitive_patterns::{self, SensitiveKind};
use serde_json::Value;

pub(super) type Kind = SensitiveKind;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Candidate {
    pub kind: Kind,
    pub area: (Point, Point),
}

pub(super) fn classify(line: &str) -> Option<Kind> {
    sensitive_patterns::classify(line)
}

struct WordRect {
    s: usize,
    e: usize,
    l: f64,
    t: f64,
    r: f64,
    b: f64,
}

fn parse_words(line: &Value, text: &str, bounds: [f64; 4]) -> Option<Vec<WordRect>> {
    let arr = line.get("words")?.as_array()?;
    if arr.len() > 256 {
        return None;
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut cursor = 0;
    for w in arr {
        let (Some(s), Some(e), Some(l), Some(t), Some(ww), Some(hh)) = (
            w["s"].as_u64(),
            w["e"].as_u64(),
            w["l"].as_f64(),
            w["t"].as_f64(),
            w["w"].as_f64(),
            w["h"].as_f64(),
        ) else {
            return None;
        };
        let (s, e) = (usize::try_from(s).ok()?, usize::try_from(e).ok()?);
        if s >= e || !text.is_char_boundary(e) || !text.get(cursor..s)?.trim().is_empty() {
            return None;
        }
        cursor = e;
        let (r, b) = (l + ww, t + hh);
        if !l.is_finite()
            || !t.is_finite()
            || !ww.is_finite()
            || !hh.is_finite()
            || ww <= 0.0
            || hh <= 0.0
            || l < bounds[0] - 1.0
            || t < bounds[1] - 1.0
            || r > bounds[2] + 1.0
            || b > bounds[3] + 1.0
        {
            return None;
        }
        out.push(WordRect { s, e, l, t, r, b });
    }
    (text[cursor..].trim().is_empty() && !out.is_empty()).then_some(out)
}

fn span_rect(
    span: std::ops::Range<usize>,
    line_rect: [f64; 4],
    words: Option<&[WordRect]>,
    size: [u32; 2],
) -> (Point, Point) {
    let pad = |x0: f64, y0: f64, x1: f64, y1: f64| {
        (
            Point {
                x: (x0.floor() - 2.0).max(0.0) as f32,
                y: (y0.floor() - 2.0).max(0.0) as f32,
            },
            Point {
                x: (x1.ceil() + 2.0).min(f64::from(size[0])) as f32,
                y: (y1.ceil() + 2.0).min(f64::from(size[1])) as f32,
            },
        )
    };
    // Never approximate glyph widths or discard disjoint portions of a secret.
    // Missing/inconsistent word offsets require a conservative whole-line mask.
    let [l, t, r, b] = words
        .unwrap_or_default()
        .iter()
        .filter(|w| w.e > span.start && w.s < span.end)
        .map(|w| [w.l, w.t, w.r, w.b])
        .reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        })
        .unwrap_or(line_rect);
    pad(l, t, r, b)
}

/// Missing, stale, oversized and malformed results are *unscanned*, not zero matches.
pub(super) fn scan(data: &Value, size: [u32; 2]) -> Option<Vec<Candidate>> {
    // OCR word boxes do not cover barcode payloads. Never report an unreviewed code as clean.
    if data
        .get("codes")
        .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
        || data.get("incomplete").is_some_and(|v| v != false)
        || data["sourceWidth"].as_u64()? != u64::from(size[0])
        || data["sourceHeight"].as_u64()? != u64::from(size[1])
    {
        return None;
    }
    let lines = data["textBlocks"].as_array()?;
    if !(1..=128).contains(&lines.len()) {
        return None;
    }
    let mut result = Vec::new();
    let mut scanned = false;
    let mut key_block = false;
    for line in lines {
        let text = line["text"].as_str()?;
        if text.len() > 16_384 {
            return None;
        }
        if text.trim().is_empty() {
            continue;
        }
        scanned = true;
        let axis = |start: &str, length: &str, limit: u32| {
            let a = line[start].as_f64()?;
            let b = a + line[length].as_f64()?;
            let limit = f64::from(limit);
            if !a.is_finite()
                || !b.is_finite()
                || a < 0.0
                || a >= limit
                || b <= a
                || b > limit + 1.0
            {
                return None;
            }
            Some((a, b))
        };
        let (lx, lr) = axis("left", "width", size[0])?;
        let (ly, lb) = axis("top", "height", size[1])?;
        let bounds = [lx, ly, lr, lb];
        if key_block || (text.contains("-----BEGIN ") && text.contains("PRIVATE KEY-----")) {
            key_block = !(text.contains("-----END ") && text.contains("PRIVATE KEY-----"));
            result.push(Candidate {
                kind: Kind::Credential,
                area: span_rect(0..text.len(), bounds, None, size),
            });
            continue;
        }
        let words = parse_words(line, text, bounds);
        for span in sensitive_patterns::find_spans(text) {
            let area = span_rect(span.start..span.end, bounds, words.as_deref(), size);
            result.push(Candidate {
                kind: span.kind,
                area,
            });
        }
    }
    (scanned && !key_block).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sensitive_lines_are_classified_without_returning_the_text() {
        for (input, expected) in [
            ("Authorization: Bearer synthetic", Some(Kind::Credential)),
            ("密钥：sk-fake0000", Some(Kind::Credential)),
            ("token=ghp_example123", Some(Kind::Credential)),
            ("Contact: dev+notes@example.test.", Some(Kind::Email)),
            ("电话：+86 138-0000-0000", Some(Kind::Phone)),
            ("+1 (202) 555-0123", Some(Kind::Phone)),
            ("task-selection", None),
            ("版本 1.0.2   2026-12-12", None),
            ("foo@localhost", None),
        ] {
            assert_eq!(classify(input), expected, "{input}");
        }
    }

    #[test]
    fn split_secret_and_incomplete_word_maps_never_leave_a_partial_mask() {
        let mut data = serde_json::json!({"sourceWidth":400,"sourceHeight":40,"textBlocks":[{
            "left":0,"top":1,"width":350,"height":12,"text":"138 1234 5678",
            "words":[{"s":0,"e":3,"l":10,"t":2,"w":30,"h":10},
                     {"s":4,"e":8,"l":120,"t":2,"w":40,"h":10},
                     {"s":9,"e":13,"l":300,"t":2,"w":40,"h":10}]}]});
        let covers = |data: &Value| {
            let found = scan(data, [400, 40]).unwrap();
            assert!(
                found
                    .iter()
                    .any(|c| c.area.0.x <= 10. && c.area.1.x >= 340.),
                "{found:?}"
            );
        };
        covers(&data);
        data["textBlocks"][0]["words"]
            .as_array_mut()
            .unwrap()
            .remove(1);
        covers(&data);
        data["textBlocks"][0]["text"] = "电话：138 1234 5678".into();
        data["textBlocks"][0]["words"][0]["e"] = 1.into();
        covers(&data);
        data["textBlocks"][0]["width"] = 2.into();
        assert!(!scan(&data, [400, 40]).unwrap().is_empty());
    }
    #[test]
    fn multiline_private_key_includes_payload_and_requires_end_marker() {
        let mut data = serde_json::json!({"sourceWidth":400,"sourceHeight":40,"textBlocks":[]});
        for (i, text) in [
            "-----BEGIN PRIVATE KEY-----",
            "synthetic payload",
            "-----END PRIVATE KEY-----",
            "ordinary",
        ]
        .into_iter()
        .enumerate()
        {
            data["textBlocks"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({"text":text,"left":0,"top":10*i,"width":90,"height":10}));
            if i == 1 {
                assert!(scan(&data, [400, 40]).is_none());
            }
        }
        let matches = scan(&data, [400, 40]).unwrap();
        assert_eq!(matches.len(), 3);
        assert_eq!(matches[1].area.0.y, 8.);
    }
    #[test]
    fn word_level_boxes_isolate_secret_value_and_leave_label_visible() {
        let data = serde_json::json!({
            "sourceWidth": 400,
            "sourceHeight": 40,
            "textBlocks": [{
                "left": 10.0, "top": 8.0, "width": 320.0, "height": 18.0,
                "text": "Authorization: Bearer sk-proj-9f8a7b6c5d",
                "words": [
                    {"s": 0,  "e": 14, "l": 10.0,  "t": 8.0, "w": 110.0, "h": 18.0},
                    {"s": 15, "e": 21, "l": 128.0, "t": 8.0, "w": 52.0,  "h": 18.0},
                    {"s": 22, "e": 40, "l": 188.0, "t": 8.0, "w": 142.0, "h": 18.0}
                ]
            }]
        });
        let found = scan(&data, [400, 40]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, Kind::Credential);
        assert_eq!(found[0].area.0, Point { x: 186.0, y: 6.0 });
        assert_eq!(found[0].area.1, Point { x: 332.0, y: 28.0 });
    }

    #[test]
    fn truncated_or_unlocated_native_text_is_not_a_clean_scan() {
        use otter_core::native_ocr_text::{to_attachment_payload, LineBox, OcrDocument};
        let line = LineBox {
            text: "note".into(),
            left: 1.,
            top: 1.,
            width: 12.,
            height: 10.,
            words: Vec::new(),
        };
        let mut doc = OcrDocument {
            source_width: 100,
            source_height: 32,
            full_text: "note".into(),
            lines: vec![line.clone()],
        };
        assert_eq!(scan(&to_attachment_payload(&doc), [100, 32]), Some(vec![]));
        doc.full_text.push_str("\ndev@example.test");
        assert!(scan(&to_attachment_payload(&doc), [100, 32]).is_none());
        doc.lines = vec![line; 129];
        doc.full_text = vec!["note"; 129].join("\n");
        assert!(scan(&to_attachment_payload(&doc), [100, 32]).is_none());
    }

    #[test]
    fn invalid_line_invalidates_the_scan_but_clean_lines_are_distinct() {
        let mut data = serde_json::json!({"sourceWidth":100,"sourceHeight":32,"textBlocks":[
            {"left":0.1,"top":1.0,"width":20.1,"height":31.0,"text":"ordinary text"}
        ]});
        assert_eq!(scan(&data, [100, 32]), Some(vec![]));
        data["textBlocks"][0]["text"] = "a@b.test".into();
        assert_eq!(
            scan(&data, [100, 32]).unwrap()[0].area,
            (Point::default(), Point { x: 23., y: 32. })
        );
        assert!(scan(&data, [99, 32]).is_none());
        data["textBlocks"][0]["width"] = 1000.into();
        assert!(scan(&data, [100, 32]).is_none());
        data["fullText"] = "dev@example.test".into();
        data["textBlocks"] = serde_json::json!([{"text":"  "}]);
        assert!(scan(&data, [100, 32]).is_none());
        data["textBlocks"] = serde_json::json!([]);
        assert!(scan(&data, [100, 32]).is_none());
    }
}
