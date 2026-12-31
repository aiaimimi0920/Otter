//! Preserve host-computed formula geometry through edits to unrelated rows.
//! A split row and every equation it contributes to must switch together:
//! otherwise the previous machine text could leak beside its replacement.
use super::{Run, Value};

/// WinRT attachment/scene limit is 128 rows. Store the connected component
/// as a bit set in the local stack ID, not the attachment or saved text.
pub(super) fn groups(runs: &[Run]) -> [u128; 128] {
    let mut groups = [0u128; 128];
    for run in runs.iter().filter(|r| r.formula()) {
        let mut component = run.sources;
        for &group in &groups {
            if group & component != 0 {
                component |= group;
            }
        }
        for (row, group) in groups.iter_mut().enumerate() {
            if component & (1 << row) != 0 {
                *group = component;
            }
        }
    }
    groups
}

fn source_bit(block: &Value) -> Option<u128> {
    let row = block["children"][0]["id"]
        .as_str()?
        .strip_prefix("ocr-text-")?;
    1u128.checked_shl(row.parse().ok()?)
}

/// Both scenes must be host-generated for the same local OCR digest. The
/// caller supplies only unchanged, unmasked row indices from the bound layer.
/// Never recover a row absent from the current selection (e.g. saved edits).
pub(in crate::desktop) fn retain_unedited(
    scene: &mut Value,
    original: &Value,
    unchanged: impl IntoIterator<Item = usize>,
) {
    let (Some(current), Some(source)) = (
        scene["children"].as_array(),
        original["children"].as_array(),
    ) else {
        return;
    };
    let mut visible = current
        .iter()
        .filter_map(source_bit)
        .fold(0u128, |acc, bit| acc | bit);
    visible &= unchanged
        .into_iter()
        .filter(|&row| row < 128)
        .fold(0u128, |acc, row| acc | (1 << row));
    let groups: Vec<_> = source
        .iter()
        .filter_map(|block| {
            let (_, mask) = block["id"].as_str()?.split_once("-local-")?;
            let mask = u128::from_str_radix(mask, 16).ok()?;
            (mask != 0 && mask & visible == mask).then_some((mask, block))
        })
        .collect();
    if groups.is_empty() {
        return;
    }
    let mut result = Vec::new();
    let mut replaced = 0u128;
    for block in current {
        let bit = source_bit(block).unwrap_or(0);
        if replaced & bit != 0 {
            continue;
        }
        if let Some(&(mask, _)) = groups.iter().find(|(mask, _)| mask & bit != 0) {
            result.extend(
                groups
                    .iter()
                    .filter_map(|&(group, node)| (group == mask).then_some(node)),
            );
            replaced |= mask;
        } else {
            result.push(block);
        }
    }
    let mut limit = otter_core::json_utf8::JsonByteLimit::count(200 * 1024 - 512);
    if result.len() <= 128 && limit.write_json(&result).is_ok() {
        scene["children"] = Value::Array(result.into_iter().cloned().collect());
    }
}
