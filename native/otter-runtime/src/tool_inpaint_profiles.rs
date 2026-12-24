//! Tool property profiles for Magic Eraser and 4-stage UI Simplify.
use otter_core::{
    magic_inpaint::InpaintEngine,
    ui_simplify::{SimplifyPalette, SimplifyScope},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MagicEraserMode {
    #[default]
    Rect,
    Brush,
}

impl MagicEraserMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rect => "rect",
            Self::Brush => "brush",
        }
    }

    pub fn from_str_name(value: &str) -> Option<Self> {
        match value {
            "rect" => Some(Self::Rect),
            "brush" => Some(Self::Brush),
            _ => None,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Rect => Self::Brush,
            Self::Brush => Self::Rect,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MagicEraserProfile {
    pub mode: MagicEraserMode,
    pub brush_size: f32,
    pub engine: InpaintEngine,
    pub auto_refill: bool,
}

impl Default for MagicEraserProfile {
    fn default() -> Self {
        Self {
            mode: MagicEraserMode::Rect,
            brush_size: 24.0,
            engine: InpaintEngine::Auto,
            auto_refill: false,
        }
    }
}

impl MagicEraserProfile {
    pub fn set_brush_size(&mut self, value: f32) -> bool {
        if !value.is_finite() || !(14.0..=48.0).contains(&value) {
            return false;
        }
        self.brush_size = value;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimplifyProfile {
    pub scope: SimplifyScope,
    pub palette: SimplifyPalette,
    pub granularity: u8,
}

impl Default for SimplifyProfile {
    fn default() -> Self {
        Self {
            scope: SimplifyScope::Region,
            palette: SimplifyPalette::Auto,
            granularity: 2,
        }
    }
}

impl SimplifyProfile {
    pub fn set_granularity(&mut self, value: u8) -> bool {
        if !(1..=3).contains(&value) {
            return false;
        }
        self.granularity = value;
        true
    }

    pub fn cycle_granularity(&mut self) {
        self.granularity = match self.granularity {
            1 => 2,
            2 => 3,
            _ => 1,
        };
    }
}
