//! Classify borrowed OCR lines. Never keep matched values in the dialog or diagnostics.
use crate::viewport::Point;
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Credential,
    Email,
    Phone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Candidate {
    pub kind: Kind,
    pub area: (Point, Point),
}

pub(super) fn classify(line: &str) -> Option<Kind> {
    let bytes = line.as_bytes();
    // Bound the search to known prefixes / labels, not arbitrary alphanumeric words.
    for prefix in [
        "bearer ",
        "basic ",
        "ghp_",
        "github_pat_",
        "gho_",
        "ghs_",
        "sk-",
        "xoxb-",
        "xoxp-",
        "glpat-",
        "akia",
        "asia",
        "api_key",
        "api-key",
        "apikey",
        "access_token",
        "client_secret",
        "password",
        "private key",
        "口令",
        "密钥",
        "密码",
    ] {
        for (start, candidate) in bytes.windows(prefix.len()).enumerate() {
            if candidate.eq_ignore_ascii_case(prefix.as_bytes())
                && (start == 0 || !bytes[start - 1].is_ascii_alphanumeric())
            {
                let rest = &bytes[start + prefix.len()..];
                let len = rest
                    .iter()
                    .filter(|b| b.is_ascii_alphanumeric())
                    .take(6)
                    .count();
                if len == 6 || (prefix == "private key" && start >= 5) {
                    return Some(Kind::Credential);
                }
            }
        }
    }
    for word in line.split(|c: char| !c.is_ascii_alphanumeric() && !".@_+-".contains(c)) {
        if word.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain
                    .trim_matches('.')
                    .split_once('.')
                    .is_some_and(|(name, suffix)| !name.is_empty() && suffix.len() >= 2)
        }) {
            return Some(Kind::Email);
        }
    }
    for word in line.split(|c: char| !c.is_ascii_digit() && !"+- ()".contains(c)) {
        let digits = word.bytes().filter(u8::is_ascii_digit);
        let count = digits.clone().count();
        let mut national = digits.clone().skip(count.saturating_sub(11));
        if ((count == 11 || count == 13 && digits.clone().take(2).eq(*b"86"))
            && national.next() == Some(b'1')
            && matches!(national.next(), Some(b'3'..=b'9')))
            || (word.trim_start().starts_with('+') && (8..=15).contains(&count))
        {
            return Some(Kind::Phone);
        }
    }
    None
}

/// Missing, stale, oversized and malformed results are *unscanned*, not zero matches.
pub(super) fn scan(data: &Value, size: [u32; 2]) -> Option<Vec<Candidate>> {
    if data.get("incomplete").is_some_and(|v| v != false)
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
            if a < 0. || a >= limit || b <= a || b > limit + 1.0 {
                return None;
            }
            // Pad both sides of the reported line, including anti-aliased edges.
            Some((
                (a.floor() - 2.).max(0.) as f32,
                (b.ceil() + 2.).min(limit) as f32,
            ))
        };
        let (x, right) = axis("left", "width", size[0])?;
        let (y, bottom) = axis("top", "height", size[1])?;
        if let Some(kind) = classify(text) {
            result.push(Candidate {
                kind,
                area: (
                    Point { x, y },
                    Point {
                        x: right,
                        y: bottom,
                    },
                ),
            });
        }
    }
    scanned.then_some(result)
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
    fn truncated_or_unlocated_native_text_is_not_a_clean_scan() {
        use otter_core::native_ocr_text::{to_attachment_payload, LineBox, OcrDocument};
        let line = LineBox {
            text: "note".into(),
            left: 1.,
            top: 1.,
            width: 12.,
            height: 10.,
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
