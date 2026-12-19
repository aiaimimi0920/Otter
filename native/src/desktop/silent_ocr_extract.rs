//! Pure Loom extension `Outcome` text extraction for silent screen OCR.
use crate::loom_extension_session::{EffectKind, Outcome};
use serde_json::Value;

pub(super) fn non_blank(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(|c| c == '\r' || c == '\n');
    (!trimmed.trim().is_empty()).then(|| trimmed.to_owned())
}

fn extract_clipboard_text(outcome: &Outcome) -> Option<String> {
    outcome
        .effects()
        .iter()
        .filter(|e| *e.kind() == EffectKind::ClipboardWriteText)
        .find_map(|e| {
            e.payload()
                .get("text")
                .and_then(Value::as_str)
                .and_then(non_blank)
        })
}

fn extract_block_lines(body: &Value) -> Option<String> {
    let blocks = body.get("textBlocks").and_then(Value::as_array)?;
    let lines: Vec<(f64, f64, &str)> = blocks
        .iter()
        .filter_map(|block| {
            let text = block
                .get("text")
                .and_then(Value::as_str)?
                .trim_matches(|c| c == '\r' || c == '\n');
            if text.trim().is_empty() {
                return None;
            }
            let y = block
                .get("top")
                .or_else(|| block.get("y"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let x = block
                .get("left")
                .or_else(|| block.get("x"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            Some((y, x, text))
        })
        .collect();
    match lines.as_slice() {
        [] => return None,
        [(_, _, text)] => return Some((*text).to_owned()),
        _ => {}
    }
    // Preserve source order for equal geometry; emit directly in that order instead of
    // permuting the records, collecting a second list and copying the joined text again.
    let order = otter_core::sort::indices_by(lines.len(), &mut |a, b| {
        lines[a]
            .0
            .total_cmp(&lines[b].0)
            .then_with(|| lines[a].1.total_cmp(&lines[b].1))
            .then_with(|| a.cmp(&b))
    });
    let len = lines
        .iter()
        .try_fold(lines.len() - 1, |n, line| n.checked_add(line.2.len()))?;
    let mut joined = String::new();
    joined.try_reserve_exact(len).ok()?;
    for i in order {
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.push_str(lines[i].2);
    }
    Some(joined)
}

fn extract_attachment_text(outcome: &Outcome) -> Option<String> {
    for effect in outcome.effects() {
        if *effect.kind() != EffectKind::AttachmentUpsert {
            continue;
        }
        let payload = effect.payload();
        let plugin = payload
            .get("pluginId")
            .and_then(Value::as_str)
            .unwrap_or(outcome.plugin());
        if plugin != crate::extension_visual::OCR
            || payload.get("typeId").and_then(Value::as_str)
                != Some(crate::extension_visual::OCR_RESULT)
        {
            continue;
        }
        let body = payload.get("payload").unwrap_or(payload);
        if let Some(full) = body
            .get("fullText")
            .and_then(Value::as_str)
            .and_then(non_blank)
        {
            return Some(full);
        }
        if let Some(blocks) = extract_block_lines(body) {
            return Some(blocks);
        }
    }
    None
}

pub(super) fn extract_text(outcome: &Outcome) -> Option<String> {
    extract_clipboard_text(outcome).or_else(|| extract_attachment_text(outcome))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn equal_or_missing_coordinates_keep_source_order_and_whitespace() {
        let body = json!({"textBlocks": [
            {"text": "\n一  "}, {"text": " \t"}, {"text": "  二\r\n"}, {"text": "三\n四"}
        ]});
        assert_eq!(
            extract_block_lines(&body).as_deref(),
            Some("一  \n  二\n三\n四")
        );
        assert_eq!(extract_block_lines(&json!({"textBlocks": []})), None);
        assert_eq!(
            extract_block_lines(&json!({"textBlocks": [{"text":"\n a \r"}]})).as_deref(),
            Some(" a ")
        );
    }

    #[test]
    fn block_fallback_sorts_by_top_then_left_and_ignores_blank_entries() {
        let body = json!({
            "textBlocks": [
                { "text": "  \n ", "top": 0.0, "left": 0.0 },
                { "text": "right", "top": 12.0, "left": 80.0 },
                { "text": "second\r\n", "top": 36.0, "left": 4.0 },
                { "text": "left", "top": 12.0, "left": 10.0 }
            ]
        });
        assert_eq!(
            extract_block_lines(&body).as_deref(),
            Some("left\nright\nsecond")
        );
        assert_eq!(non_blank("\r\n   \t \n"), None);
        assert_eq!(non_blank("\nhello\r\n").as_deref(), Some("hello"));
    }
}
