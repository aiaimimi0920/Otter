//! Stages 3 & 4 of container-aware UI simplification:
//! Stage 3 snaps sibling column baselines (±4 px), normalizes heights per semantic tier,
//! resolves overlaps, and protects `focus_rect` in Invert mode.
//! Stage 4 picks luminance-adaptive palette fills and renders sub-pixel AA SDF shapes.
use super::{
    stage1::sample_local_container_bg, stage2::RawElement, Placeholder, PlaceholderKind,
    SimplifyPalette,
};
use crate::{
    magic_inpaint::{InpaintError, InpaintPatch},
    pixels::{self, Pixels},
    translation_block_layout::PixelRect,
    translation_color_fit::{self as color, Rgb},
};

const COLUMN_SNAP_PX: usize = 4;

/// Execute Stage 3 alignment/normalization & Stage 4 palette resolution.
pub(crate) fn layout_and_style(
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    divider_mask: &[bool],
    mut raw: Vec<RawElement>,
    palette: SimplifyPalette,
    focus_guard: Option<PixelRect>,
) -> Vec<Placeholder> {
    if let Some(focus) = focus_guard {
        raw.retain(|el| !fully_inside(el.rect, focus));
    }
    if raw.is_empty() {
        return Vec::new();
    }

    // Stage 2 already absorbed enclosed labels. Partial overlaps still need erasure.
    raw.sort_by_key(|el| match el.kind {
        PlaceholderKind::RoundedPill => 0,
        PlaceholderKind::Circle => 1,
        PlaceholderKind::TitleBar => 2,
        PlaceholderKind::BodyBar => 3,
        PlaceholderKind::RoundedRect => 4,
    });

    // Snap vertically adjacent sibling items with left edges within ±4 px to shared column baseline.
    snap_columns(&mut raw, region);

    // Normalize heights per tier toward tier median (staying vertically centered).
    for tier in [PlaceholderKind::TitleBar, PlaceholderKind::BodyBar] {
        normalize_tier_height(&mut raw, tier, region);
    }

    raw.into_iter()
        .map(|el| {
            let container_bg =
                sample_local_container_bg(source, size, region, divider_mask, el.rect);
            let fill = choose_fill(container_bg, el.kind, el.dominant_rgb, palette);
            let radius = match el.kind {
                PlaceholderKind::Circle => el.rect.width.min(el.rect.height) as f32 * 0.5,
                PlaceholderKind::RoundedPill => el.rect.height as f32 * 0.45,
                PlaceholderKind::TitleBar => (el.rect.height as f32 * 0.35).clamp(2.0, 8.0),
                PlaceholderKind::BodyBar => (el.rect.height as f32 * 0.40).clamp(2.0, 6.0),
                PlaceholderKind::RoundedRect => {
                    (el.rect.width.min(el.rect.height) as f32 * 0.22).clamp(2.0, 8.0)
                }
            };
            Placeholder {
                rect: el.rect,
                kind: el.kind,
                container_bg,
                fill,
                radius,
            }
        })
        .collect()
}

fn snap_columns(items: &mut [RawElement], region: PixelRect) {
    let mut visited = vec![false; items.len()];
    for i in 0..items.len() {
        if visited[i]
            || !matches!(
                items[i].kind,
                PlaceholderKind::TitleBar | PlaceholderKind::BodyBar
            )
        {
            continue;
        }
        let anchor_x = items[i].rect.x;
        let mut group = vec![i];
        visited[i] = true;
        for j in (i + 1)..items.len() {
            if !visited[j]
                && items[j].kind == items[i].kind
                && items[j].rect.x.abs_diff(anchor_x) <= COLUMN_SNAP_PX
            {
                visited[j] = true;
                group.push(j);
            }
        }
        if group.len() < 2 {
            continue;
        }
        // Never shrink the original ink footprint when aligning a column.
        let snapped = group
            .iter()
            .map(|&idx| items[idx].rect.x)
            .min()
            .unwrap()
            .max(region.x);
        for idx in group {
            let r = &mut items[idx].rect;
            let right = r.right().min(region.right());
            if right > snapped + 2 {
                r.x = snapped;
                r.width = right - snapped;
            }
        }
    }
}

fn normalize_tier_height(items: &mut [RawElement], tier: PlaceholderKind, region: PixelRect) {
    let mut heights: Vec<usize> = items
        .iter()
        .filter(|el| el.kind == tier)
        .map(|el| el.rect.height)
        .collect();
    if heights.len() < 2 {
        return;
    }
    heights.sort_unstable();
    let target = heights[heights.len() / 2];
    for el in items.iter_mut().filter(|el| el.kind == tier) {
        if el.rect.height < target && el.rect.height.abs_diff(target) <= target.div_ceil(3).max(2) {
            let center_y = el.rect.y + el.rect.height / 2;
            let new_y = center_y.saturating_sub(target / 2).max(region.y);
            let new_bottom = (new_y + target).min(region.bottom());
            if new_bottom > new_y + 1 {
                el.rect.y = new_y;
                el.rect.height = new_bottom - new_y;
            }
        }
    }
}

fn choose_fill(
    bg: Rgb,
    kind: PlaceholderKind,
    dominant: Option<Rgb>,
    palette: SimplifyPalette,
) -> Rgb {
    let lum = color::lightness(bg);
    let dark_bg = lum < 128;

    // Preserve muted desaturated hue of accent buttons/pills in Auto & Accent modes.
    if kind == PlaceholderKind::RoundedPill
        && matches!(palette, SimplifyPalette::Auto | SimplifyPalette::Accent)
    {
        if let Some(dom) = dominant {
            let sat = dom.into_iter().max().unwrap() - dom.into_iter().min().unwrap();
            if sat >= 28 {
                let muted = color::mix(dom, bg, 82);
                return muted;
            }
        }
    }

    match palette {
        SimplifyPalette::Auto => match (dark_bg, kind) {
            (true, PlaceholderKind::TitleBar) => color::mix(bg, [226, 232, 240], 96),
            (true, PlaceholderKind::RoundedPill) => color::mix(bg, [148, 163, 184], 88),
            (true, _) => color::mix(bg, [186, 198, 214], 68),
            (false, PlaceholderKind::TitleBar) => color::mix(bg, [71, 85, 105], 88),
            (false, PlaceholderKind::RoundedPill) => color::mix(bg, [100, 116, 139], 84),
            (false, _) => color::mix(bg, [120, 132, 148], 68),
        },
        SimplifyPalette::Light => match kind {
            PlaceholderKind::TitleBar => [186, 193, 204],
            PlaceholderKind::RoundedPill => [170, 179, 192],
            _ => [206, 212, 222],
        },
        SimplifyPalette::Dark => match kind {
            PlaceholderKind::TitleBar => [92, 102, 118],
            PlaceholderKind::RoundedPill => [78, 88, 104],
            _ => [66, 75, 89],
        },
        SimplifyPalette::Accent => match (dark_bg, kind) {
            (true, PlaceholderKind::TitleBar) => [178, 204, 88],
            (false, PlaceholderKind::TitleBar) => [118, 142, 52],
            (true, _) => color::mix(bg, [196, 218, 110], 72),
            (false, _) => color::mix(bg, [132, 152, 74], 56),
        },
    }
}

/// Render simplified patch strictly within `region` using `pixels::reserve`.
pub(crate) fn render_patch(
    source: &[u8],
    size: (usize, usize),
    region: PixelRect,
    divider_mask: &[bool],
    placeholders: &[Placeholder],
    focus_guard: Option<PixelRect>,
) -> Result<InpaintPatch, InpaintError> {
    let area = region
        .width
        .checked_mul(region.height)
        .ok_or(InpaintError::Budget)?;
    let bytes = area.checked_mul(4).ok_or(InpaintError::Budget)?;
    // A sidecar may contain many overlapping rectangles. Bound total paint work
    // independently of patch storage before walking any of those footprints.
    let mut remaining = area.saturating_mul(8);
    for ph in placeholders {
        remaining = remaining
            .checked_sub(ph.rect.width * ph.rect.height)
            .ok_or(InpaintError::Budget)?;
    }
    let lease = pixels::reserve(bytes).ok_or(InpaintError::Budget)?;
    let mut out = vec![0u8; bytes];
    // Outside the footprint keep the layer transparent, including protected dividers.

    for ph in placeholders {
        // Erase with the sampled local background and composite the antialiased
        // placeholder in the same pass. Never blend with original glyph pixels.
        let erase = ph.rect.padded(1, size);
        let x0 = erase.x.max(region.x);
        let y0 = erase.y.max(region.y);
        let x1 = erase.right().min(region.right());
        let y1 = erase.bottom().min(region.bottom());
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let cx = ph.rect.x as f32 + ph.rect.width as f32 * 0.5;
        let cy = ph.rect.y as f32 + ph.rect.height as f32 * 0.5;
        let hw = ph.rect.width as f32 * 0.5;
        let hh = ph.rect.height as f32 * 0.5;
        for gy in y0..y1 {
            let ly = gy - region.y;
            let py = gy as f32 + 0.5;
            // A short border inset from both ends of a pill is its outline, not a
            // table rule. Longer lines extending past either end remain protected.
            let outline = ph.kind == PlaceholderKind::RoundedPill
                && (gy <= ph.rect.y || gy + 2 >= ph.rect.bottom())
                && !divider_mask[ly * region.width + x0 - region.x]
                && !divider_mask[ly * region.width + x1 - region.x - 1];
            for gx in x0..x1 {
                if focus_guard.is_some_and(|f| point_in(gx, gy, f)) {
                    continue;
                }
                let lx = gx - region.x;
                let idx = ly * region.width + lx;
                if divider_mask[idx] && !outline {
                    continue;
                }
                let px_f = gx as f32 + 0.5;
                let d = match ph.kind {
                    PlaceholderKind::Circle => {
                        let r = hw.min(hh);
                        (px_f - cx).hypot(py - cy) - r
                    }
                    _ => sd_rounded_box(px_f - cx, py - cy, hw, hh, ph.radius),
                };
                let cov = smoothstep(0.65, -0.65, d);
                let dst = &mut out[idx * 4..idx * 4 + 4];
                let a = source[(gy * size.0 + gx) * 4 + 3];
                let w = (cov * 256.0).round().clamp(0.0, 256.0) as u16;
                let mixed = color::mix(ph.container_bg, ph.fill, w);
                let rgb = premul(mixed, a);
                dst.copy_from_slice(&[rgb[2], rgb[1], rgb[0], a]);
            }
        }
    }

    Ok(InpaintPatch {
        rect: region,
        pixels: Pixels::from_reserved(out, lease),
        used_fmm: false,
    })
}

#[inline]
fn sd_rounded_box(px: f32, py: f32, hw: f32, hh: f32, radius: f32) -> f32 {
    let r = radius.min(hw).min(hh).max(0.0);
    let qx = px.abs() - hw + r;
    let qy = py.abs() - hh + r;
    // Only a corner has two positive components. Straight sections and
    // interior pixels have the same signed distance without a square root.
    if qx > 0.0 && qy > 0.0 {
        qx.hypot(qy) - r
    } else {
        qx.max(qy) - r
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn premul(rgb: Rgb, alpha: u8) -> Rgb {
    if alpha == 255 {
        return rgb;
    }
    rgb.map(|v| ((u16::from(v) * u16::from(alpha) + 127) / 255) as u8)
}

#[inline]
fn point_in(x: usize, y: usize, r: PixelRect) -> bool {
    x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
}

#[inline]
fn fully_inside(a: PixelRect, b: PixelRect) -> bool {
    a.x >= b.x && a.right() <= b.right() && a.y >= b.y && a.bottom() <= b.bottom()
}
