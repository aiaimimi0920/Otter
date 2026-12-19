//! Match baseline Intl zh-CN/base/numeric ordering; preencode names and reuse system ICU resource ownership.
use windows::{
    core::{s, Result},
    Win32::Globalization::*,
};
pub(super) fn sorted(names: Vec<String>) -> Result<Vec<String>> {
    let collator = super::super::text_collation::Collator::new(
        s!("zh_CN"),
        &[
            (UCOL_STRENGTH, UCOL_PRIMARY),
            (UCOL_NUMERIC_COLLATION, UCOL_ON),
            (UCOL_CASE_LEVEL, UCOL_OFF),
            (UCOL_NORMALIZATION_MODE, UCOL_ON),
            (UCOL_ALTERNATE_HANDLING, UCOL_NON_IGNORABLE),
            (UCOL_CASE_FIRST, UCOL_OFF),
        ],
    )?;
    // Names come from fixed GDI LOGFONTW fields; preencoding avoids repeated allocations in comparison hot paths.
    let encoded: Vec<Vec<u16>> = names
        .iter()
        .map(|name| name.encode_utf16().collect())
        .collect();
    // Explicit index tie-breaker preserves original order for equal base weights without driftsort scratch allocation.
    let mut order = otter_core::sort::indices_by(encoded.len(), &mut |ia, ib| {
        collator
            .compare(&encoded[ia], &encoded[ib])
            .then_with(|| ia.cmp(&ib))
    });
    let mut names = names;
    otter_core::sort::apply_permutation(&mut names, &mut order);
    Ok(names)
}
