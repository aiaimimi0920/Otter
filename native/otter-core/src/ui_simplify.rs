//! High-craft 4-stage container-aware UI simplification (`极简块化`).
//! Preserves card/sidebar backgrounds and 1–2 px structural dividers while converting text,
//! avatars, buttons/pills, and compact icons into aligned anti-aliased SDF placeholders.
use crate::{
    magic_inpaint::{InpaintError, InpaintPatch},
    pixels::{self, Pixels},
    translation_block_layout::PixelRect,
    translation_color_fit::Rgb,
};

#[path = "ui_simplify_buttons.rs"]
mod buttons;
#[path = "ui_simplify_containers.rs"]
mod containers;
#[path = "ui_simplify_fragments.rs"]
mod fragments;
#[path = "ui_simplify_ink.rs"]
mod ink;
#[path = "ui_simplify_keycaps.rs"]
mod keycaps;
#[path = "ui_simplify_rhythm.rs"]
mod rhythm;
#[path = "ui_simplify_shapes.rs"]
mod shapes;
#[path = "ui_simplify_stage1.rs"]
mod stage1;
#[path = "ui_simplify_stage2.rs"]
mod stage2;
#[path = "ui_simplify_stage3_4.rs"]
mod stage3_4;
#[path = "ui_simplify_tones.rs"]
mod tones;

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

// Keep new results within the session vector reader's limit.
pub const MAX_PLACEHOLDERS: usize = 2048;
const MAX_CC_QUEUE: usize = 131_072;

fn layout_region(
    size: (usize, usize),
    target: PixelRect,
    scope: SimplifyScope,
) -> (PixelRect, Option<PixelRect>) {
    // Focus edges are paint clips, not structural dividers. Splitting before detection
    // turns sections of a large image into pills and cuts words on unrelated rows.
    match scope {
        SimplifyScope::Region => (target, None),
        SimplifyScope::InvertFocus => (
            PixelRect {
                x: 0,
                y: 0,
                width: size.0,
                height: size.1,
            },
            Some(target),
        ),
    }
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
    let (region, focus_guard) = layout_region(usize_size, target, scope);
    let area = region.width * region.height;
    // Peak scratch includes ink masks and the span list for one container.
    let _mask_lease = pixels::reserve(area).ok_or(InpaintError::Budget)?;
    let scratch = pixels::reserve(area.checked_mul(12).ok_or(InpaintError::Budget)?)
        .ok_or(InpaintError::Budget)?;
    let divider_mask = stage1::detect_dividers(source, usize_size, region);
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let (raw, clear) = stage2::extract_elements(
        source,
        usize_size,
        region,
        &divider_mask,
        ocr_words,
        granularity.clamp(1, 3),
        &cancelled,
    )?;
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let mut placeholders = stage3_4::layout_and_style(
        source,
        usize_size,
        region,
        &divider_mask,
        raw,
        palette,
        focus_guard,
    );
    // Background-only footprints replay through the existing vector format.
    let visible = placeholders.len();
    for rect in clear {
        if focus_guard.is_some_and(|f| {
            rect.x >= f.x
                && rect.y >= f.y
                && rect.right() <= f.right()
                && rect.bottom() <= f.bottom()
        }) {
            continue;
        }
        let bg = stage1::sample_local_container_bg(source, usize_size, region, &divider_mask, rect);
        placeholders.push(Placeholder {
            rect,
            kind: PlaceholderKind::RoundedRect,
            container_bg: bg,
            fill: bg,
            radius: 0.,
        });
    }
    placeholders.rotate_left(visible);
    drop(scratch);
    let mut patches = Vec::new();
    if !placeholders.is_empty() {
        if cancelled() {
            return Err(InpaintError::Cancelled);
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
    }
    Ok(SimplifyResult {
        patches,
        placeholders,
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
        || target.width == 0
        || target.height == 0
        || target.right() > usize_size.0
        || target.bottom() > usize_size.1
        || placeholders.iter().any(|p| {
            p.rect.width == 0
                || p.rect.height == 0
                || p.rect.right() > usize_size.0
                || p.rect.bottom() > usize_size.1
                || !p.radius.is_finite()
        })
    {
        return Err(InpaintError::Geometry);
    }
    if placeholders.len() > MAX_PLACEHOLDERS {
        return Err(InpaintError::Budget);
    }
    let (region, focus_guard) = layout_region(usize_size, target, scope);
    let mut patches = Vec::new();
    if !placeholders.is_empty() {
        let _lease = pixels::reserve(region.width * region.height).ok_or(InpaintError::Budget)?;
        let divider_mask = stage1::detect_dividers(source, usize_size, region);
        patches.push(stage3_4::render_patch(
            source,
            usize_size,
            region,
            &divider_mask,
            placeholders,
            focus_guard,
        )?);
    }
    Ok(patches)
}

#[cfg(test)]
#[path = "ui_simplify_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ui_simplify_rows_tests.rs"]
mod rows_tests;

#[cfg(test)]
#[path = "ui_simplify_profile_tests.rs"]
mod profile_tests;
