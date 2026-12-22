//! High-craft 4-stage container-aware UI simplification (`极简块化`).
//! Preserves card/sidebar backgrounds and 1–2 px structural dividers while converting text,
//! avatars, buttons/pills, and compact icons into aligned anti-aliased SDF placeholders.
use crate::{
    magic_inpaint::{InpaintError, InpaintPatch},
    pixels::Pixels,
    translation_block_layout::PixelRect,
    translation_color_fit::Rgb,
};

#[path = "ui_simplify_stage1.rs"]
mod stage1;
#[path = "ui_simplify_stage2.rs"]
mod stage2;
#[path = "ui_simplify_stage3_4.rs"]
mod stage3_4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SimplifyScope {
    #[default]
    Region,
    InvertFocus,
}

impl SimplifyScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Region => "region",
            Self::InvertFocus => "invert",
        }
    }

    pub fn from_str_name(value: &str) -> Option<Self> {
        match value {
            "region" => Some(Self::Region),
            "invert" => Some(Self::InvertFocus),
            _ => None,
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Region => Self::InvertFocus,
            Self::InvertFocus => Self::Region,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SimplifyPalette {
    #[default]
    Auto,
    Light,
    Dark,
    Accent,
}

impl SimplifyPalette {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Light, Self::Dark, Self::Accent];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Accent => "accent",
        }
    }

    pub fn from_str_name(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "accent" => Some(Self::Accent),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OcrWordBox {
    pub rect: PixelRect,
    pub text_height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceholderKind {
    TitleBar,
    BodyBar,
    RoundedPill,
    Circle,
    RoundedRect,
}

impl PlaceholderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TitleBar => "title",
            Self::BodyBar => "body",
            Self::RoundedPill => "pill",
            Self::Circle => "circle",
            Self::RoundedRect => "rect",
        }
    }

    pub fn from_str_name(value: &str) -> Option<Self> {
        match value {
            "title" => Some(Self::TitleBar),
            "body" => Some(Self::BodyBar),
            "pill" => Some(Self::RoundedPill),
            "circle" => Some(Self::Circle),
            "rect" => Some(Self::RoundedRect),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placeholder {
    pub rect: PixelRect,
    pub kind: PlaceholderKind,
    pub container_bg: Rgb,
    pub fill: Rgb,
    pub radius: f32,
}

#[derive(Clone, Debug)]
pub struct SimplifyResult {
    pub patches: Vec<InpaintPatch>,
    pub placeholders: Vec<Placeholder>,
}

/// Compute up to 4 non-overlapping outer complement bands (`top`, `bottom`, `left`, `right`)
/// around `focus_rect` inside `image_size`, strictly excluding every pixel of `focus_rect`.
pub fn simplify_invert_bands(image_size: (u32, u32), focus_rect: PixelRect) -> Vec<PixelRect> {
    let w = image_size.0 as usize;
    let h = image_size.1 as usize;
    let fx0 = focus_rect.x.min(w);
    let fy0 = focus_rect.y.min(h);
    let fx1 = focus_rect.right().min(w);
    let fy1 = focus_rect.bottom().min(h);
    let mut bands = Vec::with_capacity(4);
    if fy0 > 0 && w > 0 {
        bands.push(PixelRect {
            x: 0,
            y: 0,
            width: w,
            height: fy0,
        });
    }
    if fy1 < h && w > 0 {
        bands.push(PixelRect {
            x: 0,
            y: fy1,
            width: w,
            height: h - fy1,
        });
    }
    let mid_h = fy1.saturating_sub(fy0);
    if fx0 > 0 && mid_h > 0 {
        bands.push(PixelRect {
            x: 0,
            y: fy0,
            width: fx0,
            height: mid_h,
        });
    }
    if fx1 < w && mid_h > 0 {
        bands.push(PixelRect {
            x: fx1,
            y: fy0,
            width: w - fx1,
            height: mid_h,
        });
    }
    bands
}

/// Execute the full 4-stage container-aware simplify pipeline.
pub fn simplify(
    source: &Pixels,
    size: (u32, u32),
    target: PixelRect,
    scope: SimplifyScope,
    palette: SimplifyPalette,
    granularity: u8,
    ocr_words: &[OcrWordBox],
    cancelled: impl Fn() -> bool,
) -> Result<SimplifyResult, InpaintError> {
    let usize_size = (size.0 as usize, size.1 as usize);
    if usize_size
        .0
        .checked_mul(usize_size.1)
        .and_then(|n| n.checked_mul(4))
        != Some(source.len())
        || target.width == 0
        || target.height == 0
        || target.right() > usize_size.0
        || target.bottom() > usize_size.1
    {
        return Err(InpaintError::Geometry);
    }
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let clamped_granularity = granularity.clamp(1, 3);
    let (regions, focus_guard) = match scope {
        SimplifyScope::Region => (vec![target], None),
        SimplifyScope::InvertFocus => (simplify_invert_bands(size, target), Some(target)),
    };
    let mut patches = Vec::with_capacity(regions.len());
    let mut all_placeholders = Vec::new();
    for region in regions {
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        let divider_mask = stage1::detect_dividers(source, usize_size, region);
        let raw = stage2::extract_elements(
            source,
            usize_size,
            region,
            &divider_mask,
            ocr_words,
            clamped_granularity,
        );
        let placeholders = stage3_4::layout_and_style(
            source,
            usize_size,
            region,
            &divider_mask,
            raw,
            palette,
            focus_guard,
        );
        if placeholders.is_empty() {
            continue;
        }
        let patch = stage3_4::render_patch(
            source,
            usize_size,
            region,
            &divider_mask,
            &placeholders,
            focus_guard,
        )?;
        patches.push(patch);
        all_placeholders.extend(placeholders);
    }
    Ok(SimplifyResult {
        patches,
        placeholders: all_placeholders,
    })
}

/// Re-render a previously serialized list of `Placeholder`s without re-running OCR/CC extraction.
pub fn render_placeholders(
    source: &Pixels,
    size: (u32, u32),
    target: PixelRect,
    scope: SimplifyScope,
    placeholders: &[Placeholder],
) -> Result<Vec<InpaintPatch>, InpaintError> {
    let usize_size = (size.0 as usize, size.1 as usize);
    if usize_size
        .0
        .checked_mul(usize_size.1)
        .and_then(|n| n.checked_mul(4))
        != Some(source.len())
    {
        return Err(InpaintError::Geometry);
    }
    let (regions, focus_guard) = match scope {
        SimplifyScope::Region => (vec![target], None),
        SimplifyScope::InvertFocus => (simplify_invert_bands(size, target), Some(target)),
    };
    let mut patches = Vec::new();
    for region in regions {
        let local: Vec<Placeholder> = placeholders
            .iter()
            .copied()
            .filter(|ph| {
                ph.rect.x < region.right()
                    && ph.rect.right() > region.x
                    && ph.rect.y < region.bottom()
                    && ph.rect.bottom() > region.y
            })
            .collect();
        if local.is_empty() {
            continue;
        }
        let divider_mask = stage1::detect_dividers(source, usize_size, region);
        patches.push(stage3_4::render_patch(
            source,
            usize_size,
            region,
            &divider_mask,
            &local,
            focus_guard,
        )?);
    }
    Ok(patches)
}

#[cfg(test)]
#[path = "ui_simplify_tests.rs"]
mod tests;
