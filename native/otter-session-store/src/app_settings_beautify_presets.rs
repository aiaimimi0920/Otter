//! Named multi-preset slots (`exportBeautifyPresets`) for Beautify exports and quick pin copy.
//! Stored under an additive root key so legacy `exportBeautifyDefault` stays 100% compatible.
use super::{BeautifySavedTemplate, Document, SavedHeader, SavedRatio};
use serde::Serialize;

const KEY: &str = "exportBeautifyPresets";
pub const MAX_BEAUTIFY_PRESETS: usize = 6;
const MAX_NAME_LEN: usize = 40;
const MAX_ID_LEN: usize = 32;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeautifyPresetSlot {
    pub id: String,
    pub name: String,
    pub template: BeautifySavedTemplate,
    pub auto_balance: bool,
}
otter_core::impl_json_object! {
    for BeautifyPresetSlot (deny_unknown) {
        req "id" => id: String,
        req "name" => name: String,
        req "template" => template: BeautifySavedTemplate,
        def "autoBalance" => auto_balance: bool,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeautifyPresets {
    pub active: usize,
    pub slots: Vec<BeautifyPresetSlot>,
}
otter_core::impl_json_object! {
    for BeautifyPresets (deny_unknown) {
        req "active" => active: usize,
        req "slots" => slots: Vec<BeautifyPresetSlot>,
    }
}

impl BeautifyPresetSlot {
    pub fn display_label(&self) -> String {
        match self.id.as_str() {
            "default" => crate::ui_text::text("beautify-preset-default").into(),
            "social" => crate::ui_text::text("beautify-preset-social").into(),
            "doc" => crate::ui_text::text("beautify-preset-doc").into(),
            "dark" => crate::ui_text::text("beautify-preset-dark").into(),
            _ => self.name.clone(),
        }
    }

    pub fn is_builtin(&self) -> bool {
        matches!(self.id.as_str(), "default" | "social" | "doc" | "dark")
    }

    fn validate(&self) -> Result<(), String> {
        if self.id.is_empty()
            || self.id.len() > MAX_ID_LEN
            || self.id.chars().any(char::is_control)
            || self.name.is_empty()
            || self.name.chars().count() > MAX_NAME_LEN
            || self.name.chars().any(char::is_control)
        {
            return Err("Invalid beautify preset identity".into());
        }
        self.template.validate()
    }
}

impl Default for BeautifyPresets {
    fn default() -> Self {
        Self::defaults()
    }
}

impl BeautifyPresets {
    pub fn defaults() -> Self {
        Self {
            active: 0,
            slots: vec![
                BeautifyPresetSlot {
                    id: "default".into(),
                    name: "Default".into(),
                    template: BeautifySavedTemplate {
                        enabled: true,
                        background: "adaptive".into(),
                        ratio: SavedRatio::Auto,
                        padding: 48,
                        radius: 16,
                        strength: 35,
                        header: SavedHeader::None,
                        colors: [[255, 126, 95], [254, 180, 123]],
                    },
                    auto_balance: true,
                },
                BeautifyPresetSlot {
                    id: "social".into(),
                    name: "Social Card".into(),
                    template: BeautifySavedTemplate {
                        enabled: true,
                        background: "sunset".into(),
                        ratio: SavedRatio::Landscape,
                        padding: 64,
                        radius: 20,
                        strength: 45,
                        header: SavedHeader::Mac,
                        colors: [[255, 126, 95], [254, 180, 123]],
                    },
                    auto_balance: true,
                },
                BeautifyPresetSlot {
                    id: "doc".into(),
                    name: "Clean Doc".into(),
                    template: BeautifySavedTemplate {
                        enabled: true,
                        background: "white".into(),
                        ratio: SavedRatio::Auto,
                        padding: 32,
                        radius: 12,
                        strength: 20,
                        header: SavedHeader::None,
                        colors: [[255, 255, 255], [255, 255, 255]],
                    },
                    auto_balance: true,
                },
                BeautifyPresetSlot {
                    id: "dark".into(),
                    name: "Dark Minimal".into(),
                    template: BeautifySavedTemplate {
                        enabled: true,
                        background: "graphite".into(),
                        ratio: SavedRatio::Auto,
                        padding: 40,
                        radius: 14,
                        strength: 40,
                        header: SavedHeader::None,
                        colors: [[31, 41, 51], [31, 41, 51]],
                    },
                    auto_balance: false,
                },
            ],
        }
    }

    pub fn active_slot(&self) -> &BeautifyPresetSlot {
        let idx = self.active.min(self.slots.len().saturating_sub(1));
        &self.slots[idx]
    }

    pub fn active_slot_mut(&mut self) -> &mut BeautifyPresetSlot {
        let idx = self.active.min(self.slots.len().saturating_sub(1));
        self.active = idx;
        &mut self.slots[idx]
    }

    pub fn add_slot_from_active(&mut self, label: String) -> Option<usize> {
        if self.slots.len() >= MAX_BEAUTIFY_PRESETS {
            return None;
        }
        let mut n = self.slots.len() + 1;
        let id = loop {
            let candidate = format!("custom-{n}");
            if !self.slots.iter().any(|s| s.id == candidate) {
                break candidate;
            }
            n += 1;
        };
        let base = self.active_slot().clone();
        let name = if label.trim().is_empty() {
            format!("Preset {n}")
        } else {
            label.trim().chars().take(MAX_NAME_LEN).collect()
        };
        self.slots.push(BeautifyPresetSlot {
            id,
            name,
            template: base.template,
            auto_balance: base.auto_balance,
        });
        let idx = self.slots.len() - 1;
        self.active = idx;
        Some(idx)
    }

    pub fn remove_slot(&mut self, index: usize) -> bool {
        if self.slots.len() <= 1 || index >= self.slots.len() || self.slots[index].is_builtin() {
            return false;
        }
        self.slots.remove(index);
        if self.active >= self.slots.len() {
            self.active = self.slots.len() - 1;
        }
        true
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.slots.is_empty()
            || self.slots.len() > MAX_BEAUTIFY_PRESETS
            || self.active >= self.slots.len()
        {
            return Err("Invalid beautify presets count or active index".into());
        }
        let mut ids = std::collections::HashSet::with_capacity(self.slots.len());
        for slot in &self.slots {
            slot.validate()?;
            if !ids.insert(slot.id.as_str()) {
                return Err("Duplicate beautify preset id".into());
            }
        }
        Ok(())
    }
}

impl Document {
    /// Only seed the default slot for profiles predating named presets. Explicit slots
    /// must never be overwritten by an unrelated remembered export on opening the sheet.
    pub fn beautify_preferences(
        &self,
    ) -> Result<(Option<BeautifySavedTemplate>, BeautifyPresets), String> {
        let saved = self.export_beautify_memory()?;
        let presets = self.export_beautify_presets()?.unwrap_or_else(|| {
            let mut presets = BeautifyPresets::default();
            if let Some((template, balance)) = &saved {
                let slot = presets.active_slot_mut();
                slot.template = template.clone();
                slot.auto_balance = *balance;
            }
            presets
        });
        Ok((saved.map(|(t, _)| t), presets))
    }

    pub fn export_beautify_presets(&self) -> Result<Option<BeautifyPresets>, String> {
        let Some(raw) = self.root.get(KEY) else {
            return Ok(None);
        };
        let presets: BeautifyPresets =
            serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
        presets.validate()?;
        Ok(Some(presets))
    }

    pub fn set_export_beautify_presets(&mut self, presets: BeautifyPresets) -> Result<(), String> {
        presets.validate()?;
        otter_core::btree::raw_put(&mut self.root, KEY, super::raw_value(&presets)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_export_seeds_only_missing_presets() {
        let mut doc = Document::default();
        let presets = BeautifyPresets::default();
        let mut saved = presets.active_slot().template.clone();
        saved.enabled = !saved.enabled;
        doc.set_export_beautify_memory(Some((saved.clone(), false)))
            .unwrap();
        let (_, seeded) = doc.beautify_preferences().unwrap();
        assert_eq!(seeded.active_slot().template, saved);
        assert!(!seeded.active_slot().auto_balance);
        doc.set_export_beautify_presets(presets.clone()).unwrap();
        assert_eq!(doc.beautify_preferences().unwrap(), (Some(saved), presets));
    }

    #[test]
    fn beautify_presets_round_trip_and_preserve_foreign_keys() {
        let mut doc = Document::decode(br#"{"foreign":{"keep":true}}"#).unwrap();
        assert!(doc.export_beautify_presets().unwrap().is_none());
        let mut presets = BeautifyPresets::defaults();
        let added = presets.add_slot_from_active("Blog Shot".into()).unwrap();
        assert_eq!(added, 4);
        presets.active_slot_mut().template.padding = 72;
        doc.set_export_beautify_presets(presets.clone()).unwrap();
        let reloaded = Document::decode(&doc.encode().unwrap()).unwrap();
        assert_eq!(reloaded.export_beautify_presets().unwrap(), Some(presets));
        let root: serde_json::Value = serde_json::from_slice(&reloaded.encode().unwrap()).unwrap();
        assert_eq!(root["foreign"], json!({"keep": true}));
    }

    #[test]
    fn beautify_presets_fail_closed_for_invalid_payloads() {
        assert!(Document::decode(br#"{"exportBeautifyPresets":{"active":0,"slots":[]}}"#).is_err());
        let mut presets = BeautifyPresets::defaults();
        presets.active = 9;
        assert!(presets.validate().is_err());
        let mut full = BeautifyPresets::defaults();
        assert!(full.add_slot_from_active("Five".into()).is_some());
        assert!(full.add_slot_from_active("Six".into()).is_some());
        assert!(full.add_slot_from_active("Seven".into()).is_none());
        assert!(full.remove_slot(5));
        assert!(!full.remove_slot(0));
    }
}
