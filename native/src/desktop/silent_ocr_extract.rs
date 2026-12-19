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
    let mut lines: Vec<(usize, f64, f64, &str)> = blocks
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
        .enumerate()
        .map(|(idx, (y, x, text))| (idx, y, x, text))
        .collect();
    otter_core::sort::by(&mut lines, &mut |a, b| {
        a.1.total_cmp(&b.1)
            .then_with(|| a.2.total_cmp(&b.2))
            .then_with(|| a.0.cmp(&b.0))
    });
    let joined: Vec<&str> = lines.into_iter().map(|(_, _, _, text)| text).collect();
    non_blank(&joined.join("\n"))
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
