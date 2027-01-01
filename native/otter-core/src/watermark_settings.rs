//! Serializable watermark settings and layout mapping shared across export and Preferences UI.
use crate::{
    impl_json_object, invisible_watermark,
    watermark_layout::{Anchor, Layout},
    watermark_text,
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Settings {
    pub enabled: bool,
    pub pattern: String,
    pub position: u8,
    pub angle: i16,
    pub step: [u32; 2],
    pub size: u8,
    pub rgb: u32,
    pub opacity: u8,
    pub invisible: invisible_watermark::Config,
}

impl_json_object! {
    for Settings (deny_unknown) {
        req "enabled" => enabled: bool,
        req "pattern" => pattern: String,
        req "position" => position: u8,
        req "angle" => angle: i16,
        req "step" => step: [u32; 2],
        req "size" => size: u8,
        req "rgb" => rgb: u32,
        req "opacity" => opacity: u8,
        def "invisible" => invisible: invisible_watermark::Config,
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            pattern: "Otter".into(),
            position: 4,
            angle: -30,
            step: [240, 144],
            size: 32,
            rgb: 0xffffff,
            opacity: 65,
            invisible: Default::default(),
        }
    }
}

impl Settings {
    pub fn has_any(&self) -> bool {
        self.enabled || self.invisible.enabled
    }

    pub fn valid(&self) -> bool {
        watermark_text::validate(&self.pattern).is_ok()
            && self.position <= 5
            && (-45..=45).contains(&self.angle)
            && self.step.iter().all(|n| (48..=1_000_000).contains(n))
            && (8..=96).contains(&self.size)
            && self.rgb <= 0xffffff
            && (5..=80).contains(&self.opacity)
            && self.invisible.valid()
    }

    pub fn layout(&self) -> Layout {
        match self.position {
            0 => Layout::Tile {
                angle: self.angle,
                step: self.step,
            },
            1 => Layout::Badge(Anchor::TopLeft),
            2 => Layout::Badge(Anchor::TopRight),
            3 => Layout::Badge(Anchor::BottomLeft),
            4 => Layout::Badge(Anchor::BottomRight),
            _ => Layout::Badge(Anchor::BottomCenter),
        }
    }

    pub fn app(&self, resolve: &dyn Fn() -> Option<String>) -> Option<String> {
        let needs_app = (self.enabled && self.pattern.contains("{sourceApp}"))
            || (self.invisible.enabled && self.invisible.pattern.contains("{sourceApp}"));
        (self.valid() && needs_app).then(resolve).flatten()
    }
}
