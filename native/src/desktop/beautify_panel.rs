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

pub(super) const BG_BASE: i32 = 360; // 360..=368 (9 presets)
pub(super) const RATIO_BASE: i32 = 370; // 370..=374 (5 ratios)
pub(super) const HEADER_BASE: i32 = 375; // 375..=377 (3 headers)

pub(super) const BACKGROUNDS: [&str; 9] = [
    "sunset",
    "ocean",
    "violet",
    "mint",
    "slate",
    "white",
    "graphite",
    "transparent",
    "custom",
];

const SWATCH_RGB: [[u32; 2]; 8] = [
    [0xFF7E5F, 0xFEB47B],
    [0x36D1DC, 0x5B86E5],
    [0x8E2DE2, 0x4A00E0],
    [0x11998E, 0x38EF7D],
    [0x2C3E50, 0x4CA1AF],
    [0xF4F6FA; 2],
    [0x1E222B; 2],
    [0; 2], // transparent checker
];

pub(super) const RATIOS: [(Ratio, &str); 5] = [
    (Ratio::Auto, "Auto"),
    (Ratio::Landscape, "16:9"),
    (Ratio::Classic, "4:3"),
    (Ratio::Square, "1:1"),
    (Ratio::Portrait, "9:16"),
];

pub(super) struct Controls {
    pub(super) enabled: bool,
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
        [TOGGLE, FIRST_COLOR, LAST_COLOR]
            .into_iter()
            .chain(BG_BASE..BG_BASE + 9)
            .chain(RATIO_BASE..RATIO_BASE + 5)
            .chain(HEADER_BASE..HEADER_BASE + 3)
    }

    pub(super) fn is_custom_bg(&self) -> bool {
        self.enabled && BACKGROUNDS[self.background] == "custom"
    }

    pub(super) fn valid_numbers(&self, _h: HWND) -> bool {
        true
    }

    pub(super) fn style_for(&self, id: i32) -> Option<Style> {
        match id {
            TOGGLE => Some(Style::SwitchCard {
                on: self.enabled,
                note: crate::ui_text::text("beautify-collapsed-note"),
            }),
            id if (BG_BASE..BG_BASE + 8).contains(&id) => {
                let idx = (id - BG_BASE) as usize;
                let [first, last] = SWATCH_RGB[idx];
                Some(Style::Gradient {
                    first,
                    last,
                    checker: idx == 7,
                    active: self.enabled && self.background == idx,
                })
            }
            id if id == BG_BASE + 8 => Some(Style::Pill {
                active: self.enabled && self.background == 8,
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
