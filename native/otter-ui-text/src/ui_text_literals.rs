//! Sorted u32 offsets, not per-label pointers/allocations or OS relocations.
use super::DisplayLanguage;

const TEXT: &str = include_str!(concat!(env!("OUT_DIR"), "/label-text.utf8"));
const ROWS: &[[u32; 3]] = include!(concat!(env!("OUT_DIR"), "/label-offsets.rs"));

pub(super) fn get(language: DisplayLanguage, id: &str) -> Option<&'static str> {
    let rows = &ROWS[..ROWS.len() - 1]; // generator appends an end sentinel
    let i = rows
        .binary_search_by(|&[key, en, _]| TEXT[key as usize..en as usize].cmp(id))
        .ok()?;
    let [_, en, zh] = rows[i];
    Some(match language {
        DisplayLanguage::English => &TEXT[en as usize..zh as usize],
        DisplayLanguage::SimplifiedChinese => &TEXT[zh as usize..ROWS[i + 1][0] as usize],
    })
}
