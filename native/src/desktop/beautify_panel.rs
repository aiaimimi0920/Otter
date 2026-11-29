//! Native export controls share the same immutable settings snapshot as the encoder.
use super::{label, worker::Preview};
use crate::desktop::export::source_resolution::beautify::{Header, Settings};
use crate::ui_text::{format, text};
use otter_core::beautify_layout::Ratio;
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

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Controls {
    enabled: bool,
    background: usize,
    ratio: usize,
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
            ratio: 0,
            padding: 24,
            radius: 8,
            strength: 35,
            header: Header::None,
            colors: [[255, 126, 95], [254, 180, 123]],
        }
    }
}

impl Controls {
    pub(super) fn expand(&mut self) {
        self.enabled = true;
    }
    pub(super) fn valid(&self) -> bool {
        self.background < BACKGROUNDS.len()
            && self.ratio < RATIOS.len()
            && self.padding <= 256
            && self.padding % 8 == 0
            && self.radius <= 48
            && self.radius % 4 == 0
            && matches!(self.strength, 0 | 20 | 35 | 60)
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
    pub(super) fn command(&mut self, id: i32) -> bool {
        if id == TOGGLE {
            self.enabled = !self.enabled;
            return true;
        }
        if !self.enabled {
            return false;
        }
        match id {
            BACKGROUND => self.background = (self.background + 1) % BACKGROUNDS.len(),
            ASPECT => self.ratio = (self.ratio + 1) % RATIOS.len(),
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
            value.ratio = RATIOS[self.ratio].0;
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
        label(
            hwnd,
            TOGGLE,
            text(if self.enabled {
                "beautify-disable"
            } else {
                "beautify-enable"
            }),
        )?;
        for id in BACKGROUND..=LAST_COLOR {
            let child = GetDlgItem(Some(hwnd), id)?;
            let visible =
                self.enabled && (id < FIRST_COLOR || BACKGROUNDS[self.background] == "custom");
            let _ = ShowWindow(child, if visible { SW_SHOW } else { SW_HIDE });
        }
        if self.enabled {
            let preset = text(match self.background {
                0 => "beautify-sunset",
                1 => "beautify-ocean",
                2 => "beautify-violet",
                3 => "beautify-mint",
                4 => "beautify-slate",
                5 => "beautify-white",
                6 => "beautify-graphite",
                7 => "beautify-transparent",
                _ => "beautify-custom",
            });
            label(hwnd, BACKGROUND, preset)?;
            label(hwnd, ASPECT, RATIOS[self.ratio].1)?;
            for (id, key, value) in [
                (PADDING, "beautify-padding", self.padding),
                (RADIUS, "beautify-radius", self.radius),
            ] {
                label(
                    hwnd,
                    id,
                    &format(key, &[("value", value.to_string().into())]),
                )?;
            }
            label(
                hwnd,
                SHADOW,
                &format(
                    "beautify-shadow-strength",
                    &[("value", self.strength.to_string().into())],
                ),
            )?;
            label(
                hwnd,
                HEADER,
                text(match self.header {
                    Header::None => "beautify-header-none",
                    Header::Mac => "beautify-header-mac",
                    Header::Windows => "beautify-header-windows",
                }),
            )?;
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
