//! Native export controls share the same immutable settings snapshot as the encoder.
use super::{label, worker::Preview};
use crate::desktop::export::source_resolution::beautify::{Header, Settings};
use crate::ui_text::{format, text};
use otter_core::beautify_layout::Ratio;
#[path = "beautify_panel_fields.rs"]
mod fields;
use windows::{
    core::Result,
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{GetDlgItem, ShowWindow, SW_HIDE, SW_SHOW},
    },
};

pub(super) const TOGGLE: i32 = 301;
pub(super) const BACKGROUND: i32 = 302;
pub(super) const ASPECT: i32 = 303;
pub(super) const PADDING: i32 = 304;
pub(super) const RADIUS: i32 = 305;
pub(super) const SHADOW: i32 = 306;
pub(super) const HEADER: i32 = 307;
pub(super) const FIRST_COLOR: i32 = 308;
pub(super) const LAST_COLOR: i32 = 309;

const BACKGROUNDS: [&str; 9] = [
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
const RATIOS: [(Ratio, &str); 5] = [
    (Ratio::Auto, "Auto"),
    (Ratio::Landscape, "16:9"),
    (Ratio::Classic, "4:3"),
    (Ratio::Square, "1:1"),
    (Ratio::Portrait, "9:16"),
];

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Controls {
    enabled: bool,
    background: usize,
    ratio: Ratio,
    padding: u32,
    radius: u32,
    strength: u8,
    header: Header,
    colors: [[u8; 3]; 2],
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
        }
    }
}

impl Controls {
    pub(super) fn active_preset(&self) -> i32 {
        if self.enabled {
            BACKGROUND
        } else {
            TOGGLE
        }
    }
    pub(super) unsafe fn choose_color(&mut self, hwnd: HWND, id: i32) -> bool {
        if !self.enabled
            || BACKGROUNDS[self.background] != "custom"
            || !(FIRST_COLOR..=LAST_COLOR).contains(&id)
        {
            return false;
        }
        use crate::{desktop::color_dialog, stroke_style::Color};
        let slot = &mut self.colors[(id - FIRST_COLOR) as usize];
        let [r, g, b] = *slot;
        if let Some(Color(r, g, b)) = color_dialog::choose(hwnd, Color(r, g, b)) {
            *slot = [r, g, b];
        }
        true
    }
    pub(super) fn set_ratio(&mut self, text: &str) -> bool {
        let Some(ratio) = Self::parse_ratio(text) else {
            return false;
        };
        self.ratio = ratio;
        self.enabled = true;
        true
    }
    fn parse_ratio(text: &str) -> Option<Ratio> {
        if let Some((ratio, _)) = RATIOS
            .iter()
            .find(|(_, s)| s.eq_ignore_ascii_case(text.trim()))
        {
            return Some(*ratio);
        }
        let (x, y) = text.split_once(':')?;
        Some(Ratio::Custom(
            x.trim().parse().ok()?,
            y.trim().parse().ok()?,
        ))
    }
    #[cfg(test)]
    pub(super) fn command(&mut self, id: i32) -> bool {
        if id == TOGGLE {
            *self = Self::default(); // Original is a preset, not an enable switch.
            return true;
        }
        if !(BACKGROUND..=HEADER).contains(&id) {
            return false;
        }
        let previously_enabled = self.enabled;
        self.enabled = true;
        match id {
            BACKGROUND if !previously_enabled => {}
            BACKGROUND => self.background = (self.background + 1) % BACKGROUNDS.len(),
            PADDING => self.padding = (self.padding + 8) % 264,
            RADIUS => self.radius = (self.radius + 4) % 52,
            SHADOW => {
                self.strength = match self.strength {
                    0 => 20,
                    20 => 35,
                    35 => 60,
                    _ => 0,
                }
            }
            HEADER => self.header = self.header.next(),
            _ => return false,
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

    pub(super) unsafe fn render(&self, hwnd: HWND) -> Result<()> {
        for id in BACKGROUND..=LAST_COLOR {
            let child = GetDlgItem(Some(hwnd), id)?;
            let visible = id < FIRST_COLOR || BACKGROUNDS[self.background] == "custom";
            let _ = ShowWindow(child, if visible { SW_SHOW } else { SW_HIDE });
        }
        {
            fields::select(
                hwnd,
                BACKGROUND,
                if self.enabled { self.background + 1 } else { 0 },
            );
            label(
                hwnd,
                SHADOW,
                &format(
                    "beautify-shadow-strength",
                    &[("value", self.strength.to_string().into())],
                ),
            )?;
            fields::select(
                hwnd,
                HEADER,
                match self.header {
                    Header::None => 0,
                    Header::Mac => 1,
                    Header::Windows => 2,
                },
            );
            for (id, key, [r, g, b]) in [
                (FIRST_COLOR, "beautify-first-color", self.colors[0]),
                (LAST_COLOR, "beautify-last-color", self.colors[1]),
            ] {
                label(
                    hwnd,
                    id,
                    &format(key, &[("color", format!("#{r:02X}{g:02X}{b:02X}").into())]),
                )?;
            }
        }
        Ok(())
    }
}
