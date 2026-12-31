//! Embedded interface messages with an English source contract and explicit fallback.

pub use fluent_bundle::FluentValue;
pub use otter_core::display_language::DisplayLanguage;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[path = "ui_text_catalog.rs"]
mod catalog;
#[path = "ui_text_contract.rs"]
mod contract;
#[path = "ui_text_literals.rs"]
mod literals;

static LANGUAGE: AtomicU8 = AtomicU8::new(DisplayLanguage::English as u8);
static CATALOGS: OnceLock<catalog::Catalogs> = OnceLock::new();

fn catalogs() -> &'static catalog::Catalogs {
    CATALOGS.get_or_init(|| {
        catalog::Catalogs::embedded()
            .expect("embedded interface messages must satisfy their contract")
    })
}

pub fn current_language() -> DisplayLanguage {
    match LANGUAGE.load(Ordering::Relaxed) {
        0 => DisplayLanguage::English,
        1 => DisplayLanguage::SimplifiedChinese,
        _ => unreachable!("only DisplayLanguage discriminants are stored"),
    }
}

/// The Application owner persists settings and refreshes windows around this call.
pub fn set_language(language: DisplayLanguage) {
    LANGUAGE.store(language as u8, Ordering::Relaxed);
}

#[track_caller]
pub fn text(id: &str) -> &'static str {
    text_for(current_language(), id)
}

/// Borrow from immutable, once-initialized storage rather than leaking allocations.
#[track_caller]
pub fn text_for(language: DisplayLanguage, id: &str) -> &'static str {
    literals::get(language, id).unwrap_or_else(|| catalogs().text(language, id))
}

#[track_caller]
pub fn format(id: &str, arguments: &[(&str, FluentValue<'_>)]) -> String {
    format_for(current_language(), id, arguments)
}

#[track_caller]
#[inline(never)]
pub fn format_owned(id: &str, arguments: &mut [(&str, FluentValue<'_>)]) -> String {
    format_for_owned(current_language(), id, arguments)
}

#[track_caller]
#[inline(never)]
pub fn format_for_owned(
    language: DisplayLanguage,
    id: &str,
    arguments: &mut [(&str, FluentValue<'_>)],
) -> String {
    if let Some(label) = literals::get(language, id) {
        assert!(arguments.is_empty(), "incorrect arguments for {id}");
        return label.to_owned();
    }
    catalogs().format_owned(language, id, arguments)
}

#[track_caller]
#[inline(never)]
fn format_for1_inner(
    language: DisplayLanguage,
    id: &str,
    k1: &'static str,
    v1: FluentValue<'_>,
) -> String {
    format_for_owned(language, id, &mut [(k1, v1)])
}

#[track_caller]
#[inline]
pub fn format_for1<'a>(
    language: DisplayLanguage,
    id: &str,
    k1: &'static str,
    v1: impl Into<FluentValue<'a>>,
) -> String {
    format_for1_inner(language, id, k1, v1.into())
}

#[track_caller]
#[inline(never)]
fn format_for3_inner(
    language: DisplayLanguage,
    id: &str,
    k1: &'static str,
    v1: FluentValue<'_>,
    k2: &'static str,
    v2: FluentValue<'_>,
    k3: &'static str,
    v3: FluentValue<'_>,
) -> String {
    format_for_owned(language, id, &mut [(k1, v1), (k2, v2), (k3, v3)])
}

#[track_caller]
#[inline]
pub fn format_for3<'a, 'b, 'c>(
    language: DisplayLanguage,
    id: &str,
    k1: &'static str,
    v1: impl Into<FluentValue<'a>>,
    k2: &'static str,
    v2: impl Into<FluentValue<'b>>,
    k3: &'static str,
    v3: impl Into<FluentValue<'c>>,
) -> String {
    format_for3_inner(language, id, k1, v1.into(), k2, v2.into(), k3, v3.into())
}

#[track_caller]
#[inline(never)]
fn format1_inner(id: &str, k1: &'static str, v1: FluentValue<'_>) -> String {
    format_owned(id, &mut [(k1, v1)])
}

#[track_caller]
#[inline]
pub fn format1<'a>(id: &str, k1: &'static str, v1: impl Into<FluentValue<'a>>) -> String {
    format1_inner(id, k1, v1.into())
}

#[track_caller]
#[inline(never)]
fn format2_inner(
    id: &str,
    k1: &'static str,
    v1: FluentValue<'_>,
    k2: &'static str,
    v2: FluentValue<'_>,
) -> String {
    format_owned(id, &mut [(k1, v1), (k2, v2)])
}

#[track_caller]
#[inline]
pub fn format2<'a, 'b>(
    id: &str,
    k1: &'static str,
    v1: impl Into<FluentValue<'a>>,
    k2: &'static str,
    v2: impl Into<FluentValue<'b>>,
) -> String {
    format2_inner(id, k1, v1.into(), k2, v2.into())
}

#[track_caller]
#[inline(never)]
fn format3_inner(
    id: &str,
    k1: &'static str,
    v1: FluentValue<'_>,
    k2: &'static str,
    v2: FluentValue<'_>,
    k3: &'static str,
    v3: FluentValue<'_>,
) -> String {
    format_owned(id, &mut [(k1, v1), (k2, v2), (k3, v3)])
}

#[track_caller]
#[inline]
pub fn format3<'a, 'b, 'c>(
    id: &str,
    k1: &'static str,
    v1: impl Into<FluentValue<'a>>,
    k2: &'static str,
    v2: impl Into<FluentValue<'b>>,
    k3: &'static str,
    v3: impl Into<FluentValue<'c>>,
) -> String {
    format3_inner(id, k1, v1.into(), k2, v2.into(), k3, v3.into())
}

#[track_caller]
#[inline(never)]
fn format4_inner(
    id: &str,
    k1: &'static str,
    v1: FluentValue<'_>,
    k2: &'static str,
    v2: FluentValue<'_>,
    k3: &'static str,
    v3: FluentValue<'_>,
    k4: &'static str,
    v4: FluentValue<'_>,
) -> String {
    format_owned(id, &mut [(k1, v1), (k2, v2), (k3, v3), (k4, v4)])
}

#[track_caller]
#[inline]
pub fn format4<'a, 'b, 'c, 'd>(
    id: &str,
    k1: &'static str,
    v1: impl Into<FluentValue<'a>>,
    k2: &'static str,
    v2: impl Into<FluentValue<'b>>,
    k3: &'static str,
    v3: impl Into<FluentValue<'c>>,
    k4: &'static str,
    v4: impl Into<FluentValue<'d>>,
) -> String {
    format4_inner(
        id,
        k1,
        v1.into(),
        k2,
        v2.into(),
        k3,
        v3.into(),
        k4,
        v4.into(),
    )
}

#[track_caller]
pub fn format_for(
    language: DisplayLanguage,
    id: &str,
    arguments: &[(&str, FluentValue<'_>)],
) -> String {
    if let Some(label) = literals::get(language, id) {
        assert!(arguments.is_empty(), "incorrect arguments for {id}");
        return label.to_owned();
    }
    catalogs().format(language, id, arguments)
}

#[cfg(test)]
#[path = "ui_text_source_tests.rs"]
mod source_tests;
#[cfg(test)]
#[path = "ui_text_tests.rs"]
mod tests;
