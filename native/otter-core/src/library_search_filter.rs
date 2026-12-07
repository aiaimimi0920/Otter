//! Search only caller-supplied index fields. No filenames are opened, and no
//! content extraction or OCR is requested to answer a query.
#[derive(Default)]
pub struct Query(Vec<String>);

/// Lowercase once on the index worker, not once per keystroke per favorite.
/// Field boundaries remain searchable as whitespace, not accidental substrings.
#[derive(Default)]
pub struct IndexText(String);

impl IndexText {
    pub fn favorite(label: &str, id: &str, source: &str, extra: &str) -> Self {
        let mut text = Self::default();
        for field in [label, id, source, extra] {
            if !field.is_empty() {
                if !text.0.is_empty() {
                    text.0.push(' ');
                }
                // Match the query's whole-string casing, including final sigma.
                text.0.push_str(&field.to_lowercase());
            }
        }
        text
    }

    pub fn matches(&self, query: &Query) -> bool {
        query.0.iter().all(|word| self.0.contains(word))
    }
}

/// Bounded text from optional, already saved metadata. Keep only a short
/// snippet per field so a large OCR result cannot dominate the index.
#[derive(Default)]
pub struct Snippet(String);

impl Snippet {
    pub fn from_saved(ocr: Option<&str>) -> Self {
        let mut result = Self::default();
        if let Some(ocr) = ocr {
            result.0.extend(ocr.chars().take(256));
        }
        result
    }

    pub fn add_label(&mut self, label: &str) {
        if !label.is_empty() {
            self.0.push(' ');
            self.0.extend(label.chars().take(128));
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl Query {
    pub fn new(text: &str) -> Self {
        let bounded: String = text.chars().take(256).collect();
        Self(bounded.split_whitespace().map(str::to_lowercase).collect())
    }
    pub fn matches(&self, metadata: &str) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let haystack = metadata.to_lowercase();
        self.0.iter().all(|w| haystack.contains(w))
    }
}
/// History timestamps use Unix milliseconds; expose a stable ISO calendar date.
pub fn date(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64 + 719468;
    let era = days / 146097;
    let day = days % 146097;
    let year = (day - day / 1460 + day / 36524 - day / 146096) / 365;
    let ordinal = day - (365 * year + year / 4 - year / 100);
    let m = (5 * ordinal + 2) / 153;
    let d = ordinal - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let y = year + 400 * era + i64::from(month <= 2);
    format!("{y:04}-{month:02}-{d:02}")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_match_across_metadata_and_dates_without_searching_pixels() {
        let fields = "合成 Editor 1920×1080 2024-02-29";
        assert!(Query::new("  1920 EDIT  合成 ").matches(fields));
        assert!(!Query::new("合成 2023").matches(fields));
        assert!(Query::new(&format!("{}absent", " ".repeat(256))).matches(""));
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1709164800000), "2024-02-29");
    }

    #[test]
    fn favorite_index_matches_separate_saved_fields_and_bounds_each_summary() {
        let ocr = format!("{}hidden", "字".repeat(256));
        let mut snippet = Snippet::from_saved(Some(&ocr));
        snippet.add_label(&format!("{}absent", "注".repeat(128)));
        snippet.add_label("合成笔记");
        let entry = IndexText::favorite(
            "800 × 600 · 2026-11-01",
            "Unit-B",
            "Synthetic Editor",
            &format!("{} ΟΔΥΣΣΕΎΣ", snippet.as_str()),
        );
        for (query, matches) in [
            ("600 editor 合成", true),
            ("2026 unit-b 字 注", true),
            ("ΟΔΥΣΣΕΎΣ", true),
            ("οδυσσεύς", true),
            ("", true),
            ("hidden", false),
            ("absent", false),
            ("Bsynthetic", false),
            ("800 missing", false),
        ] {
            assert_eq!(entry.matches(&Query::new(query)), matches, "{query}");
        }
        let empty = IndexText::favorite("", "", "", Snippet::from_saved(None).as_str());
        assert!(empty.matches(&Query::default()));
        assert!(!empty.matches(&Query::new("OCR")));
    }
}
