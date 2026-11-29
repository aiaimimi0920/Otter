//! Native export controls share the same immutable settings snapshot as the encoder.
use super::{label, worker::Preview};
use crate::desktop::export::source_resolution::beautify::Settings;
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

const BACKGROUNDS: [&str; 7] = [
    "sunset", "ocean", "violet", "mint", "slate", "white", "graphite",
];
const RATIOS: [(Ratio, &str); 5] = [
    (Ratio::Auto, "Auto"),
    (Ratio::Landscape, "16:9"),
    (Ratio::Classic, "4:3"),
    (Ratio::Square, "1:1"),
    (Ratio::Portrait, "9:16"),
];

#[derive(Clone, Copy)]
pub(super) struct Controls {
    enabled: bool,
    background: usize,
    ratio: usize,
    padding: u32,
    radius: u32,
    shadow: bool,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            enabled: false,
            background: 0,
            ratio: 0,
            padding: 24,
            radius: 8,
            shadow: true,
        }
    }
}

impl Controls {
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
            SHADOW => self.shadow = !self.shadow,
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
            "shadow":self.shadow,
        }}))?;
        if let Some(value) = &mut settings {
            value.ratio = RATIOS[self.ratio].0;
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
        for id in BACKGROUND..=SHADOW {
            let child = GetDlgItem(Some(hwnd), id)?;
            let _ = ShowWindow(child, if self.enabled { SW_SHOW } else { SW_HIDE });
        }
        if self.enabled {
            let preset = text(match self.background {
                0 => "beautify-sunset",
                1 => "beautify-ocean",
                2 => "beautify-violet",
                3 => "beautify-mint",
                4 => "beautify-slate",
                5 => "beautify-white",
                _ => "beautify-graphite",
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
                text(if self.shadow {
                    "beautify-shadow-on"
                } else {
                    "beautify-shadow-off"
                }),
            )?;
        }
        Ok(())
    }
}
