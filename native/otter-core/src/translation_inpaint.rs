//! Budgeted source-density PBGRA patches. Callers cache them independently of editable text.
use crate::{
    pixels::{self, Pixels},
    translation_block_layout::PixelRect,
    translation_color_fit::{self as color, Field, Rgb, INK_DISTANCE},
};
#[path = "translation_frosted_scrim.rs"]
mod frost;

const PADDING: usize = 2;
const PATCH_AREA_LIMIT: usize = 1024 * 1024;
const MASK_REACH: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropKind {
    Inpaint,
    FrostedScrim,
}

#[derive(Debug)]
pub struct Patch {
    pub rect: PixelRect,
    pub pixels: Pixels,
    pub kind: BackdropKind,
    pub background: Rgb,
    pub ink: Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Geometry,
    Budget,
}

pub fn inpaint_block(
    source: &Pixels,
    size: (u32, u32),
    block: PixelRect,
    force_frosted: bool,
) -> Result<Patch, Error> {
    let size = (size.0 as usize, size.1 as usize);
    let (width, height) = size;
    if width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(source.len())
        || block.width == 0
        || block.height == 0
        || block.right() > width
        || block.bottom() > height
    {
        return Err(Error::Geometry);
    }
    let rect = block.padded(PADDING, size);
    let area = rect
        .width
        .checked_mul(rect.height)
        .filter(|&n| n <= PATCH_AREA_LIMIT)
        .ok_or(Error::Budget)?;
    // Budget the distance map, the four edge vectors and the rolling photo columns.
    let _scratch =
        pixels::reserve(area + (rect.width + rect.height) * 6 + 128 + frost::scratch_bytes(rect))
            .ok_or(Error::Budget)?;
    let lease = pixels::reserve(area * 4).ok_or(Error::Budget)?;
    let field = Field::sample(source, size, rect);
    let center = (block.x + block.width / 2, block.y + block.height / 2);
    let background = if force_frosted || field.photographic {
        field.tint()
    } else {
        field
            .row(rect, center.1 - rect.y)
            .nth(center.0 - rect.x)
            .unwrap()
    };
    let mut ink = [(0u32, [0; 3]); 256];
    let mut patched = vec![0; area * 4];
    let pairs = |y| {
        let i = ((rect.y + y) * width + rect.x) * 4;
        source[i..i + rect.width * 4].chunks_exact(4)
    };
    let mut record = |original, bg| {
        if color::ink_distance(original, bg) < INK_DISTANCE {
            return false;
        }
        let (count, sample) = &mut ink[color::lightness(original)];
        *count += 1;
        *sample = original;
        true
    };
    let mut use_frost = force_frosted;
    let final_background = if force_frosted {
        frost::render(source, size, rect, background, &mut patched, |original| {
            record(original, background);
        });
        let i = ((center.1 - rect.y) * rect.width + center.0 - rect.x) * 4;
        color::straight(&patched[i..i + 4])
    } else if field.photographic {
        let mut mask = vec![0u8; area];
        for (y, mrow) in mask.chunks_exact_mut(rect.width).enumerate() {
            for (original, m) in pairs(y).zip(mrow) {
                if record(color::straight(original), background) {
                    *m = 1;
                }
            }
        }
        // Dilate ink mask slightly so anti-aliased glyph fringes are cleaned by FMM.
        let mut dmask = vec![MASK_REACH; area];
        for (d, &m) in dmask.iter_mut().zip(&mask) {
            if m != 0 {
                *d = 0;
            }
        }
        dilate(&mut dmask, rect.width);
        for (m, &d) in mask.iter_mut().zip(&dmask) {
            if d <= 2 {
                *m = 1;
            }
        }
        match crate::magic_inpaint::inpaint_with_mask(
            source,
            size,
            rect,
            &mask,
            crate::magic_inpaint::InpaintEngine::TeleaFmm,
            &|| false,
        ) {
            Ok(fmm_patch) => {
                patched.copy_from_slice(&fmm_patch.pixels);
                let i = ((center.1 - rect.y) * rect.width + center.0 - rect.x) * 4;
                color::straight(&patched[i..i + 4])
            }
            Err(_) => {
                use_frost = true;
                frost::render(source, size, rect, background, &mut patched, |_| {});
                let i = ((center.1 - rect.y) * rect.width + center.0 - rect.x) * 4;
                color::straight(&patched[i..i + 4])
            }
        }
    } else {
        let mut mask = vec![MASK_REACH; area];
        for (y, (out, mask)) in patched
            .chunks_exact_mut(rect.width * 4)
            .zip(mask.chunks_exact_mut(rect.width))
            .enumerate()
        {
            for (((bg, original), dst), distance) in field
                .row(rect, y)
                .zip(pairs(y))
                .zip(out.chunks_exact_mut(4))
                .zip(mask)
            {
                dst[..3].copy_from_slice(&bg);
                if record(color::straight(original), bg) {
                    *distance = 0;
                }
            }
        }
        dilate(&mut mask, rect.width);
        for (y, (out, mask)) in patched
            .chunks_exact_mut(rect.width * 4)
            .zip(mask.chunks_exact(rect.width))
            .enumerate()
        {
            for ((dst, base), distance) in out.chunks_exact_mut(4).zip(pairs(y)).zip(mask) {
                let orig = [base[2], base[1], base[0]];
                let [r, g, b] = if *distance == MASK_REACH {
                    orig
                } else {
                    let rgb = frost::premultiply([dst[0], dst[1], dst[2]], base[3]);
                    match distance {
                        0..=2 => rgb,
                        3 => color::mix(orig, rgb, 171),
                        _ => color::mix(orig, rgb, 85),
                    }
                };
                dst.copy_from_slice(&[b, g, r, base[3]]);
            }
        }
        background
    };
    Ok(Patch {
        rect,
        pixels: Pixels::from_reserved(patched, lease),
        kind: if use_frost {
            BackdropKind::FrostedScrim
        } else {
            BackdropKind::Inpaint
        },
        background: final_background,
        ink: color::calibrate(median(ink).unwrap_or(final_background), final_background),
    })
}

fn median(histogram: [(u32, Rgb); 256]) -> Option<Rgb> {
    let total = histogram.iter().map(|b| b.0).sum::<u32>();
    let mut seen = 0;
    histogram.into_iter().find_map(|(count, sample)| {
        seen += count;
        (seen > total / 2).then_some(sample)
    })
}

fn dilate(mask: &mut [u8], stride: usize) {
    // Two raster passes compute the Chebyshev distance, truncated to two feather steps.
    let rows = mask.len() / stride;
    for y in 0..rows {
        let (before, current) = mask.split_at_mut(y * stride);
        let current = &mut current[..stride];
        if y != 0 {
            distance_from_row(current, &before[before.len() - stride..]);
        }
        for i in 1..stride {
            current[i] = current[i].min(current[i - 1] + 1);
        }
    }
    for y in (0..rows).rev() {
        let (before, after) = mask.split_at_mut((y + 1) * stride);
        let current = &mut before[y * stride..];
        if y + 1 != rows {
            distance_from_row(current, &after[..stride]);
        }
        for i in (0..stride - 1).rev() {
            current[i] = current[i].min(current[i + 1] + 1);
        }
    }
}

fn distance_from_row(row: &mut [u8], neighbor: &[u8]) {
    let last = row.len() - 1;
    row[0] = row[0].min(neighbor[0].min(neighbor[1.min(last)]) + 1);
    row[last] = row[last].min(neighbor[last].min(neighbor[last.saturating_sub(1)]) + 1);
    for (out, window) in row
        .iter_mut()
        .skip(1)
        .take(last.saturating_sub(1))
        .zip(neighbor.windows(3))
    {
        *out = (*out).min(window[0].min(window[1]).min(window[2]) + 1);
    }
}

#[cfg(test)]
#[path = "translation_color_fit_and_inpaint_tests.rs"]
mod tests;
