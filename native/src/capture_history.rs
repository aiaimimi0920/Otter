//! Convenience screenshot/color-pick history, entirely independent of system clipboard history and workspace recovery.
use crate::stroke_style::Color;
use serde::Serialize;

#[path = "capture_history_image.rs"]
pub(crate) mod image;
#[path = "capture_history_originals.rs"]
pub(crate) mod originals;
#[path = "capture_history_store.rs"]
pub(crate) mod store;
#[path = "capture_history_vectors.rs"]
pub(crate) mod vectors;
pub(crate) const COLOR_LIMIT: usize = 24;
pub(crate) const LIMIT: usize = 200;
pub(crate) const MAX_BYTES: usize = 24 * 1024 * 1024;
pub(crate) const MAX_OCR_TEXT_CHARS: usize = 1024;
const MAX_SOURCE_APP_CHARS: usize = 128;

pub(crate) fn normalize_ocr_snippet(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = 0usize;
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_control() && !ch.is_whitespace() {
            continue;
        }
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            if chars + 1 >= MAX_OCR_TEXT_CHARS {
                break;
            }
            out.push(' ');
            chars += 1;
            pending_space = false;
        }
        if chars >= MAX_OCR_TEXT_CHARS {
            break;
        }
        out.push(ch);
        chars += 1;
    }
    (!out.is_empty()).then_some(out)
}

pub(crate) fn normalize_source_app(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    Some(trimmed.chars().take(MAX_SOURCE_APP_CHARS).collect())
}

#[derive(Clone, Serialize)]
pub(crate) struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}
otter_core::impl_json_object! {
    for Rgb (allow_unknown) {
        req "r" => r: u8,
        req "g" => g: u8,
        req "b" => b: u8,
    }
}
#[derive(Clone, Serialize)]
pub(crate) struct Picked {
    pub hex: String,
    pub rgb: Rgb,
    pub at: u64,
}
otter_core::impl_json_object! {
    for Picked (allow_unknown) {
        req "hex" => hex: String,
        req "rgb" => rgb: Rgb,
        req "at" => at: u64,
    }
}
#[derive(Clone, Serialize)]
pub(crate) struct Screenshot {
    pub id: String,
    pub thumbnail: String,
    pub width: u32,
    pub height: u32,
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<[i32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<[i32; 4]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub monitors: Vec<[i32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_digest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ocr_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_app: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vector_digest: Option<String>,
    #[serde(skip)]
    pub preview: Option<image::Preview>,
    #[serde(skip)]
    pub pending_original: Option<crate::pixels::Pixels>,
    #[serde(skip)]
    pub pending_vectors: Option<crate::pixels::Pixels>,
    #[serde(skip)]
    pub key: std::sync::Arc<()>,
}
otter_core::impl_json_object! {
    for Screenshot (allow_unknown) {
        req "id" => id: String,
        req "thumbnail" => thumbnail: String,
        req "width" => width: u32,
        req "height" => height: u32,
        req "at" => at: u64,
        def "origin" => origin: Option<[i32; 2]>,
        def "region" => region: Option<[i32; 4]>,
        def "monitors" => monitors: Vec<[i32; 4]>,
        def "original_digest" => original_digest: Option<String>,
        def "ocr_text" => ocr_text: Option<String>,
        def "source_app" => source_app: Option<String>,
        def "vector_digest" => vector_digest: Option<String>,
    }
    skip { preview, pending_original, pending_vectors, key }
}
impl Screenshot {
    pub fn capture_origin(&self) -> Option<[i32; 2]> {
        self.origin
            .or_else(|| self.region.map(|rect| [rect[0], rect[1]]))
    }
    pub fn last_region(&self) -> Option<crate::capture_last_region::Last> {
        let rect = self.region?;
        if self.monitors.is_empty() {
            return None;
        }
        crate::capture_last_region::Last::new(rect, self.monitors.clone())
    }
}
#[derive(Clone, Default)]
pub(crate) struct Data {
    pub colors: Vec<Picked>,
    pub screenshots: Vec<Screenshot>,
    // Preserve unknown file-root extensions; never execute paths, network operations, or business actions from them.
    pub extra: serde_json::Map<String, serde_json::Value>,
}
impl Serialize for Data {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let extra_len = self
            .extra
            .keys()
            .filter(|k| !matches!(k.as_str(), "colors" | "screenshots"))
            .count();
        let mut map = serializer.serialize_map(Some(2 + extra_len))?;
        map.serialize_entry("colors", &self.colors)?;
        map.serialize_entry("screenshots", &self.screenshots)?;
        for (key, value) in &self.extra {
            if !matches!(key.as_str(), "colors" | "screenshots") {
                map.serialize_entry(key, value)?;
            }
        }
        map.end()
    }
}
impl Data {
    /// Return only stable slots; filtering must not clone or decode thumbnails.
    pub fn filter(
        &self,
        q: &otter_core::library_search_filter::Query,
        colors: &mut Vec<usize>,
        shots: &mut Vec<usize>,
    ) {
        use otter_core::library_search_filter::date;
        colors.clear();
        shots.clear();
        colors.extend(
            self.colors
                .iter()
                .enumerate()
                .filter_map(|(i, c)| q.matches(&format!("{} {}", c.hex, date(c.at))).then_some(i)),
        );
        shots.extend(self.screenshots.iter().enumerate().filter_map(|(i, s)| {
            let app = s.source_app.as_deref().unwrap_or("");
            let ocr = s.ocr_text.as_deref().unwrap_or("");
            q.matches(&format!(
                "{} {}×{} {}x{} {} {} {}",
                s.id,
                s.width,
                s.height,
                s.width,
                s.height,
                date(s.at),
                app,
                ocr
            ))
            .then_some(i)
        }));
    }
    pub fn color(&mut self, color: Color, at: u64) {
        let hex = format!("#{:02x}{:02x}{:02x}", color.0, color.1, color.2);
        self.colors.retain(|old| old.hex != hex);
        self.colors.insert(
            0,
            Picked {
                hex,
                rgb: Rgb {
                    r: color.0,
                    g: color.1,
                    b: color.2,
                },
                at,
            },
        );
        self.colors.truncate(COLOR_LIMIT);
    }
    pub fn screenshot(&mut self, entry: Screenshot) {
        self.screenshots.retain(|old| old.id != entry.id);
        self.screenshots.insert(0, entry);
        self.screenshots.truncate(LIMIT);
    }
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.screenshots.len();
        self.screenshots.retain(|entry| entry.id != id);
        before != self.screenshots.len()
    }
    pub fn by_key(&self, key: &std::sync::Arc<()>) -> Option<&Screenshot> {
        self.screenshots
            .iter()
            .find(|entry| std::sync::Arc::ptr_eq(&entry.key, key))
    }
    /// Background only; corrupt JSON roots are errors, never permission to overwrite the original as an empty cache.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        Self::decode_with(bytes, image::normalize)
    }
    fn decode_with(
        bytes: &[u8],
        prepare: impl Fn(&str) -> Result<Option<String>, String>,
    ) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("History exceeds 24 MiB".into());
        }
        let mut root: std::collections::BTreeMap<String, &serde_json::value::RawValue> =
            crate::json_utf8::from_slice(bytes).map_err(|_| "History contains malformed JSON")?;
        let mut data = Self::default();
        if let Some(Ok(entries)) = root
            .remove("colors")
            .map(|r| serde_json::from_str::<Vec<&serde_json::value::RawValue>>(r.get()))
        {
            for raw in entries {
                let Ok(mut entry) = serde_json::from_str::<Picked>(raw.get()) else {
                    continue;
                };
                let hex = entry
                    .hex
                    .trim()
                    .trim_start_matches('#')
                    .to_ascii_lowercase();
                if hex.len() != 6 || !hex.bytes().all(|ch| ch.is_ascii_hexdigit()) {
                    continue;
                }
                entry.hex = format!("#{hex}");
                // hex defines the current color; inconsistent hand-edited rgb must not change click-to-reuse semantics.
                entry.rgb = Rgb {
                    r: u8::from_str_radix(&hex[..2], 16).unwrap(),
                    g: u8::from_str_radix(&hex[2..4], 16).unwrap(),
                    b: u8::from_str_radix(&hex[4..], 16).unwrap(),
                };
                if data.colors.iter().any(|old| old.hex == entry.hex) {
                    continue;
                }
                data.colors.push(entry);
                if data.colors.len() == COLOR_LIMIT {
                    break;
                }
            }
        }
        if let Some(Ok(entries)) = root
            .remove("screenshots")
            .map(|r| serde_json::from_str::<Vec<&serde_json::value::RawValue>>(r.get()))
        {
            for raw in entries {
                let Ok(mut entry) = serde_json::from_str::<Screenshot>(raw.get()) else {
                    continue;
                };
                if entry.id.is_empty()
                    || entry.id.len() > 256
                    || entry.id.chars().any(char::is_control)
                    || entry.width == 0
                    || entry.height == 0
                    || data.screenshots.iter().any(|old| old.id == entry.id)
                {
                    continue;
                }
                if entry.region.is_some() && entry.last_region().is_none() {
                    entry.region = None;
                    entry.monitors.clear();
                }
                entry.original_digest = entry
                    .original_digest
                    .filter(|key| originals::valid_digest(key));
                entry.vector_digest = entry
                    .vector_digest
                    .filter(|key| originals::valid_digest(key));
                entry.ocr_text = entry.ocr_text.as_deref().and_then(normalize_ocr_snippet);
                entry.source_app = entry.source_app.as_deref().and_then(normalize_source_app);
                // Older versions may save a large-image fallback; the decoder scales first and never allocates the entire large image.
                if !entry.thumbnail.starts_with("data:image/") {
                    continue;
                }
                // Transient resource/COM failure is not corruption; preserve the original entry so later color picks cannot permanently delete it.
                // Only the compact encoding belongs to a disk snapshot. Drop each decoded image
                // before validating the next entry, even if the history panel is already open.
                if let Ok(Some(normalized)) = prepare(&entry.thumbnail) {
                    entry.thumbnail = normalized;
                }
                data.screenshots.push(entry);
                if data.screenshots.len() == LIMIT {
                    break;
                }
            }
        }
        for (key, raw) in root {
            if let Ok(val) = serde_json::from_str(raw.get()) {
                data.extra.insert(key, val);
            }
        }
        Ok(data)
    }
    /// New commits during startup reads take precedence and cannot be overwritten by late disk results.
    pub fn merge_recent(&mut self, recent: Self) {
        for entry in recent.colors.into_iter().rev() {
            self.color(Color(entry.rgb.r, entry.rgb.g, entry.rgb.b), entry.at);
        }
        for entry in recent.screenshots.into_iter().rev() {
            self.screenshot(entry);
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_history_tests.rs"]
mod tests;
