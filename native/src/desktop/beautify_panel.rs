//! Collapsible Beautify Frame state, preset swatches, ratio/header pills, and custom gradient colors.
use super::{label, worker::Preview};
use crate::desktop::{
    color_dialog,
    export::source_resolution::beautify::{Header, Settings},
    modal_shell::controls::Style,
};
use crate::stroke_style::Color;
use otter_core::beautify_layout::Ratio;
use windows::{
    core::Result,
    Win32::{
        Foundation::{HWND, RECT},
        UI::WindowsAndMessaging::{GetDlgItem, GetWindowRect},
    },
};

#[path = "beautify_panel_fields.rs"]
mod fields;

/// Expanded content in dialog units, excluding the always-visible card header.
pub(super) const BODY_H: i32 = 116;
pub(super) const TOGGLE: i32 = 301;
#[cfg(test)]
pub(super) const BACKGROUND: i32 = 302;
pub(super) const PADDING: i32 = 304;
pub(super) const RADIUS: i32 = 305;
pub(super) const SHADOW_LABEL: i32 = 306;
pub(super) const FIRST_COLOR: i32 = 308;
pub(super) const LAST_COLOR: i32 = 309;
pub(super) const PADDING_LABEL: i32 = 311;
pub(super) const RADIUS_LABEL: i32 = 312;
pub(super) const SHADOW_SLIDER: i32 = 313;
pub(super) const NOTE: i32 = 314;
pub(super) const BACKGROUND_LABEL: i32 = 315;
pub(super) const RATIO_LABEL: i32 = 316;
pub(super) const AUTO_BALANCE: i32 = 318;

pub(super) const PRESET_BASE: i32 = 370; // 370..=375 (up to 6 named beautify presets)
pub(super) const BG_BASE: i32 = 380; // 380..=389; 360..=363 belong to output density.
pub(super) const RATIO_BASE: i32 = 390; // 390..=394 (5 ratios)
pub(super) const HEADER_BASE: i32 = 395; // 395..=397 (3 headers)

pub(super) use crate::app_settings_document::BACKGROUNDS;

pub(super) const RATIOS: [(Ratio, &str); 5] = [
    (Ratio::Auto, "Auto"),
    (Ratio::Landscape, "16:9"),
    (Ratio::Classic, "4:3"),
    (Ratio::Square, "1:1"),
    (Ratio::Portrait, "9:16"),
];

pub(super) struct Controls {
    pub(super) enabled: bool,
    pub(super) auto_balance: bool,
    pub(super) presets: crate::app_settings_document::BeautifyPresets,
    pub(super) background: usize,
    pub(super) ratio: Ratio,
    pub(super) padding: u32,
    pub(super) radius: u32,
    pub(super) strength: u8,
    pub(super) header: Header,
    pub(super) colors: [[u8; 3]; 2],
    sliders: Option<fields::Sliders>,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_balance: false,
            presets: crate::app_settings_document::BeautifyPresets::default(),
            background: 0,
            ratio: Ratio::Auto,
            padding: 24,
            // A preset adds a frame, not an implicit crop of corner pixels.
            radius: 0,
            strength: 35,
            header: Header::None,
            colors: [[255, 126, 95], [254, 180, 123]],
            sliders: None,
        }
    }
}

impl Controls {
    pub(super) fn button_ids() -> impl Iterator<Item = i32> {
        [TOGGLE, FIRST_COLOR, LAST_COLOR, AUTO_BALANCE]
            .into_iter()
            .chain(PRESET_BASE..PRESET_BASE + 6)
            .chain(BG_BASE..BG_BASE + 10)
            .chain(RATIO_BASE..RATIO_BASE + 5)
            .chain(HEADER_BASE..HEADER_BASE + 3)
    }

    pub(super) fn apply_preset_slot(&mut self, index: usize) -> bool {
        use crate::app_settings_document::{SavedHeader, SavedRatio};
        let Some(slot) = self.presets.slots.get(index).cloned() else {
            return false;
        };
        self.presets.active = index;
        self.enabled = true;
        self.auto_balance = slot.auto_balance;
        if let Some(bg) = BACKGROUNDS
            .iter()
            .position(|&id| id == slot.template.background)
        {
            self.background = bg;
        }
        self.ratio = match slot.template.ratio {
            SavedRatio::Auto => Ratio::Auto,
            SavedRatio::Landscape => Ratio::Landscape,
            SavedRatio::Classic => Ratio::Classic,
            SavedRatio::Square => Ratio::Square,
            SavedRatio::Portrait => Ratio::Portrait,
        };
        self.header = match slot.template.header {
            SavedHeader::None => Header::None,
            SavedHeader::Mac => Header::Mac,
            SavedHeader::Windows => Header::Windows,
        };
        self.padding = slot.template.padding;
        self.radius = slot.template.radius;
        self.strength = slot.template.strength;
        self.colors = slot.template.colors;
        true
    }

    pub(super) fn is_custom_bg(&self) -> bool {
        self.enabled && BACKGROUNDS[self.background] == "custom"
    }

    pub(super) fn valid_numbers(&self, _h: HWND) -> bool {
        true
    }

    pub(super) fn style_for(&self, id: i32) -> Option<Style> {
        match id {
            TOGGLE => Some(Style::Switch { on: self.enabled }),
            AUTO_BALANCE => Some(Style::InlineSwitch {
                on: self.auto_balance,
            }),
            id if (PRESET_BASE..PRESET_BASE + 6).contains(&id) => {
                let idx = (id - PRESET_BASE) as usize;
                Some(Style::Segment {
                    active: self.enabled && self.presets.active == idx,
                })
            }
            id if id == BG_BASE => Some(Style::AdaptiveSwatch {
                active: self.enabled && self.background == 0,
            }),
            id if (BG_BASE + 1..BG_BASE + 9).contains(&id) => {
                let idx = (id - BG_BASE) as usize;
                let preset = BACKGROUNDS[idx];
                let checker = preset == "transparent";
                let (first, last) = if checker {
                    ([0; 3], [0; 3])
                } else {
                    Settings::preset_colors(preset)
                };
                let rgb = |[r, g, b]: [u8; 3]| u32::from_be_bytes([0, r, g, b]);
                Some(Style::Gradient {
                    first: rgb(first),
                    last: rgb(last),
                    checker,
                    active: self.enabled && self.background == idx,
                })
            }
            id if id == BG_BASE + 9 => Some(Style::Pill {
                active: self.enabled && self.background == 9,
            }),
            FIRST_COLOR | LAST_COLOR => {
                let [r, g, b] = self.colors[(id - FIRST_COLOR) as usize];
                let rgb = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
                Some(Style::Swatch { rgb, active: false })
            }
            id if (RATIO_BASE..RATIO_BASE + 5).contains(&id) => {
                let idx = (id - RATIO_BASE) as usize;
                Some(Style::Segment {
                    active: self.ratio == RATIOS[idx].0,
                })
            }
            id if (HEADER_BASE..HEADER_BASE + 3).contains(&id) => {
                let target = match id - HEADER_BASE {
                    0 => Header::None,
                    1 => Header::Mac,
                    _ => Header::Windows,
                };
                Some(Style::Segment {
                    active: self.header == target,
                })
            }
            _ => None,
        }
    }

    pub(super) unsafe fn choose_color(&mut self, hwnd: HWND, id: i32) -> bool {
        if !self.is_custom_bg() || !(FIRST_COLOR..=LAST_COLOR).contains(&id) {
            return false;
        }
        let slot = &mut self.colors[(id - FIRST_COLOR) as usize];
        let [r, g, b] = *slot;
        let anchor = GetDlgItem(Some(hwnd), id)
            .ok()
            .and_then(|btn| {
                let mut rc = RECT::default();
                GetWindowRect(btn, &mut rc).ok().map(|()| rc)
            })
            .unwrap_or_else(|| color_dialog::cursor_anchor(hwnd));
        if let Some(Color(nr, ng, nb)) = color_dialog::choose_anchored(hwnd, Color(r, g, b), anchor)
        {
            *slot = [nr, ng, nb];
        }
        true
    }

    pub(super) fn request(&self, preview: &mut Preview) -> Result<()> {
        let mut settings = Settings::read(&serde_json::json!({"beautify":{
            "enabled":self.enabled,
            "backgroundId":BACKGROUNDS[self.background],
            "padding":self.padding,
            "cornerRadius":self.radius,
            "shadow":self.strength > 0,
        }}))?;
        if let Some(value) = &mut settings {
            value.ratio = self.ratio;
            value.transparent = BACKGROUNDS[self.background] == "transparent";
            value.auto_balance = self.auto_balance;
            value.strength = f64::from(self.strength) / 100.;
            value.header = self.header;
            if BACKGROUNDS[self.background] == "custom" {
                value.colors = (self.colors[0], self.colors[1]);
            }
        }
        preview.wrap(settings);
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn set_ratio(&mut self, text: &str) -> bool {
        let ratio = if let Some((r, _)) = RATIOS
            .iter()
            .find(|(_, s)| s.eq_ignore_ascii_case(text.trim()))
        {
            *r
        } else {
            let Some((x, y)) = text.split_once(':') else {
                return false;
            };
            let (Ok(a), Ok(b)) = (x.trim().parse(), y.trim().parse()) else {
                return false;
            };
            Ratio::Custom(a, b)
        };
        self.ratio = ratio;
        self.enabled = true;
        true
    }

    #[cfg(test)]
    pub(super) fn command(&mut self, id: i32) -> bool {
        if id == TOGGLE {
            *self = Self::default();
            return true;
        }
        if id == BACKGROUND {
            if self.enabled {
                self.background = (self.background + 1) % BACKGROUNDS.len();
            }
            self.enabled = true;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_presets_apply_the_frame_and_balance_together() {
        let cases = [
            ("default", "adaptive", Ratio::Auto, Header::None, true),
            ("social", "sunset", Ratio::Landscape, Header::Mac, true),
            ("doc", "white", Ratio::Auto, Header::None, true),
            ("dark", "graphite", Ratio::Auto, Header::None, false),
        ];
        let mut controls = Controls::default();
        assert_eq!(controls.presets.slots.len(), cases.len());
        for (i, (id, background, ratio, header, balance)) in cases.into_iter().enumerate() {
            assert_eq!(controls.presets.slots[i].id, id);
            assert!(controls.apply_preset_slot(i), "{id}");
            assert!(controls.enabled, "{id}");
            assert_eq!(BACKGROUNDS[controls.background], background, "{id}");
            assert_eq!((controls.ratio, controls.header), (ratio, header), "{id}");
            let template = &controls.presets.slots[i].template;
            assert_eq!(
                (controls.padding, controls.radius, controls.strength),
                (template.padding, template.radius, template.strength),
                "{id}"
            );
            assert!(
                matches!(controls.style_for(AUTO_BALANCE), Some(Style::InlineSwitch { on }) if on == balance),
                "{id}"
            );
            for index in 0..cases.len() {
                let style = controls.style_for(PRESET_BASE + index as i32);
                assert!(
                    matches!(style, Some(Style::Segment { active }) if active == (index == i)),
                    "{id}: slot {index}"
                );
            }
        }
    }

    #[test]
    fn frame_preset_swatches_match_export_background_colors() {
        let controls = Controls {
            enabled: true,
            ..Controls::default()
        };
        assert!(matches!(
            controls.style_for(BG_BASE),
            Some(Style::AdaptiveSwatch { active: true })
        ));
        for (index, id) in BACKGROUNDS[1..8].iter().enumerate() {
            let Some(Style::Gradient {
                first,
                last,
                checker: false,
                ..
            }) = controls.style_for(BG_BASE + 1 + index as i32)
            else {
                panic!("missing color swatch for {id}");
            };
            let settings = Settings::read(&serde_json::json!({
                "beautify": {"enabled": true, "backgroundId": id},
            }))
            .unwrap()
            .unwrap();
            let rgb = |packed: u32| {
                let [_, r, g, b] = packed.to_be_bytes();
                [r, g, b]
            };
            assert_eq!((rgb(first), rgb(last)), settings.colors, "{id} swatch");
        }
        assert!(matches!(
            controls.style_for(BG_BASE + 8),
            Some(Style::Gradient { checker: true, .. })
        ));
        assert!(matches!(
            controls.style_for(BG_BASE + 9),
            Some(Style::Pill { active: false })
        ));
    }
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-surface",
        feature = "test-capture",
        feature = "test-canvas",
        feature = "test-save"
    )
))]
#[path = "beautify_adaptive_tests.rs"]
mod beautify_adaptive_tests;
