//! Pure data model, deduplication, attachment payload, and inert declarative Surface card builder
//! for offline QR/barcode decoding (`neuro.official/ocr.codes.v1`).
//! Decoded payloads (including URI schemes) are strictly inert copyable text — never executable links.
use serde::Serialize;
use serde_json::Value;

const MAX_CODES: usize = 16;
const MAX_CODE_TEXT_BYTES: usize = 8192;
const MAX_SCENE_BYTES: usize = 200 * 1024;
const MAX_SCENE_CHILDREN: usize = 144;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodedCode {
    pub format: String,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<[f32; 4]>,
}

/// Detect common URI schemes purely to mark decoded payloads as inert data.
/// Callers must never pass these strings to `ShellExecute` or open them automatically.
pub fn is_inert_uri(text: &str) -> bool {
    let lower = text.trim_start().to_ascii_lowercase();
    [
        "http://",
        "https://",
        "mailto:",
        "ftp://",
        "file://",
        "tel:",
        "otpauth://",
        "weixin://",
        "ms-settings:",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

fn truncate_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes.min(value.len());
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

/// Merge plain OCR text and decoded code payloads without duplicating values already present.
pub fn merge_ocr_and_codes_text(ocr_text: &str, codes: &[DecodedCode]) -> String {
    let base = ocr_text.trim();
    let mut parts: Vec<&str> = Vec::new();
    if !base.is_empty() {
        parts.push(base);
    }
    let mut seen: Vec<&str> = Vec::new();
    for code in codes.iter().take(MAX_CODES) {
        let trimmed = code.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.contains(&trimmed) {
            continue;
        }
        if !base.is_empty() && base.lines().any(|line| line.trim() == trimmed) {
            seen.push(trimmed);
            continue;
        }
        seen.push(trimmed);
        parts.push(trimmed);
    }
    parts.join("\n")
}

/// Serialize decoded codes into the `neuro.official/ocr.codes.v1` pure-data JSON schema.
pub fn to_codes_attachment_payload(
    source_width: u32,
    source_height: u32,
    codes: &[DecodedCode],
) -> Value {
    let items: Vec<Value> = codes
        .iter()
        .take(MAX_CODES)
        .filter(|c| !c.text.trim().is_empty())
        .map(|c| {
            let text = truncate_utf8(c.text.trim(), MAX_CODE_TEXT_BYTES);
            let mut obj = crate::json_obj_lit! {
                "format" => c.format.as_str(),
                "text" => text,
                "inertData" => true,
                "inertUri" => is_inert_uri(text),
            };
            if let Some([x, y, w, h]) = c.bounds {
                if [x, y, w, h].iter().all(|v| v.is_finite()) && w > 0.0 && h > 0.0 {
                    if let Value::Object(map) = &mut obj {
                        crate::btree::put_json(
                            map,
                            "bounds",
                            crate::json_obj_lit! {
                                "left" => x,
                                "top" => y,
                                "width" => w,
                                "height" => h,
                            },
                        );
                    }
                }
            }
            obj
        })
        .collect();
    crate::json_obj_lit! {
        "sourceWidth" => source_width,
        "sourceHeight" => source_height,
        "codes" => items,
        "visible" => true,
    }
}

fn percent(value: f64, maximum: u32) -> String {
    format!(
        "{:.5}%",
        (value / f64::from(maximum.max(1)) * 100.0).clamp(0.0, 100.0)
    )
}

/// Append pure-text selectable overlay cards (no `events.click`, no navigation) for decoded codes
/// to an existing `ocr-overlay-root` Surface scene while enforcing node and byte budgets.
pub fn append_codes_to_surface_scene(
    scene: &mut Value,
    source_width: u32,
    source_height: u32,
    codes: &[DecodedCode],
) {
    if codes.is_empty() || scene.get("id").and_then(Value::as_str) != Some("ocr-overlay-root") {
        return;
    }
    let src_w = source_width.max(1);
    let src_h = source_height.max(1);
    let mut used_bytes = serde_json::to_vec(scene).map_or(usize::MAX, |b| b.len());
    let Some(children) = scene.get_mut("children").and_then(Value::as_array_mut) else {
        return;
    };
    let mut fallback_idx = 0usize;
    for (index, code) in codes.iter().take(MAX_CODES).enumerate() {
        if children.len() >= MAX_SCENE_CHILDREN {
            break;
        }
        let raw_text = code.text.as_str();
        if raw_text.len() > MAX_CODE_TEXT_BYTES || raw_text.trim().is_empty() {
            continue;
        }
        let (left_px, top_px, width_px, height_px) = match code.bounds {
            Some([x, y, w, h])
                if [x, y, w, h].iter().all(|v| v.is_finite()) && w > 0.0 && h > 0.0 =>
            {
                let min_w = (f64::from(src_w) * 0.22).max(64.0).min(f64::from(src_w));
                let min_h = (f64::from(src_h) * 0.08).max(20.0).min(f64::from(src_h));
                let cw = f64::from(w).max(min_w).min(f64::from(src_w));
                let ch = f64::from(h).max(min_h).min(f64::from(src_h));
                let cx = f64::from(x).clamp(0.0, (f64::from(src_w) - cw).max(0.0));
                let cy = f64::from(y).clamp(0.0, (f64::from(src_h) - ch).max(0.0));
                (cx, cy, cw, ch)
            }
            _ => {
                let ch = (f64::from(src_h) * 0.12)
                    .clamp(24.0, 56.0)
                    .min(f64::from(src_h));
                let cw = (f64::from(src_w) * 0.92).max(16.0).min(f64::from(src_w));
                let cx = (f64::from(src_w) - cw) * 0.5;
                let gap = 4.0;
                let bottom_offset = (fallback_idx as f64 + 1.0) * (ch + gap);
                fallback_idx += 1;
                let cy = (f64::from(src_h) - bottom_offset).max(0.0);
                (cx, cy, cw, ch)
            }
        };
        let node = crate::json_obj_lit! {
            "id" => format!("ocr-code-{index}"),
            "type" => "stack",
            "layout" => crate::json_obj_lit! {
                "position" => "absolute",
                "left" => percent(left_px, src_w),
                "top" => percent(top_px, src_h),
                "width" => percent(width_px, src_w),
                "height" => percent(height_px, src_h),
            },
            "style" => crate::json_obj_lit! {
                "background" => "#0e1218",
                "borderColor" => "#d9ff38",
                "borderWidth" => 1,
            },
            "children" => vec![crate::json_obj_lit! {
                "id" => format!("ocr-code-text-{index}"),
                "type" => "text",
                "props" => crate::json_obj_lit! {
                    "text" => raw_text,
                    "selectable" => true,
                },
                "layout" => crate::json_obj_lit! {
                    "width" => "100%",
                    "height" => "100%",
                },
                "style" => crate::json_obj_lit! {
                    "color" => "#f7f8ef",
                    "fontSize" => "min(45cqh, 5cqw)",
                    "whiteSpace" => "nowrap",
                },
            }],
        };
        let approx = serde_json::to_vec(&node).map_or(usize::MAX, |b| b.len());
        if used_bytes.saturating_add(approx).saturating_add(1) > MAX_SCENE_BYTES {
            break;
        }
        used_bytes += approx;
        children.push(node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_deduplicates_and_marks_uri_payloads_inert_without_events() {
        let codes = vec![
            DecodedCode {
                format: "QR_CODE".into(),
                text: "https://example.invalid/login?a=1".into(),
                bounds: Some([10.0, 20.0, 80.0, 80.0]),
            },
            DecodedCode {
                format: "QR_CODE".into(),
                text: "https://example.invalid/login?a=1".into(),
                bounds: None,
            },
            DecodedCode {
                format: "CODE_128".into(),
                text: "OTTER-42".into(),
                bounds: None,
            },
        ];
        assert!(is_inert_uri(&codes[0].text));
        assert!(!is_inert_uri(&codes[2].text));
        assert_eq!(
            merge_ocr_and_codes_text("Header\nOTTER-42", &codes),
            "Header\nOTTER-42\nhttps://example.invalid/login?a=1"
        );
        assert_eq!(
            merge_ocr_and_codes_text("   ", &codes),
            "https://example.invalid/login?a=1\nOTTER-42"
        );

        let payload = to_codes_attachment_payload(320, 240, &codes);
        assert_eq!(payload["codes"][0]["inertData"], true);
        assert_eq!(payload["codes"][0]["inertUri"], true);
        assert_eq!(payload["codes"][2]["inertUri"], false);

        let mut scene = crate::json_obj_lit! {
            "id" => "ocr-overlay-root",
            "type" => "stack",
            "props" => crate::json_obj_lit! { "visible" => true },
            "children" => Vec::<Value>::new(),
        };
        append_codes_to_surface_scene(&mut scene, 320, 240, &codes[..1]);
        let card = &scene["children"][0];
        assert_eq!(card["id"], "ocr-code-0");
        assert!(card.get("events").is_none());
        assert_eq!(card["children"][0]["props"]["selectable"], true);
        assert!(card["children"][0].get("events").is_none());
        assert_eq!(card["children"][0]["props"]["text"], codes[0].text);
        let mut long = codes[0].clone();
        long.text = format!(" {} end ", "中文ABC".repeat(280));
        scene["children"] = serde_json::json!([]);
        append_codes_to_surface_scene(&mut scene, 320, 240, std::slice::from_ref(&long));
        assert_eq!(
            scene["children"][0]["children"][0]["props"]["text"],
            long.text
        );
    }
}
