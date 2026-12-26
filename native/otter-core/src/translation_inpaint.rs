//! Budgeted source-density PBGRA patches. Callers cache them independently of editable text.
use crate::{
    pixels::{self, Pixels},
    translation_block_layout::PixelRect,
    translation_color_fit::{self as color, Field, Rgb, INK_DISTANCE},
};
#[path = "translation_frosted_scrim.rs"]
mod frost;
#[path = "translation_inline_surfaces.rs"]
mod surfaces;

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
    Cancelled,
}

pub fn inpaint_block(
    source: &Pixels,
    size: (u32, u32),
    block: PixelRect,
    force_frosted: bool,
) -> Result<Patch, Error> {
    inpaint_block_cancellable(source, size, block, force_frosted, &|| false)
}

pub fn inpaint_block_cancellable(
    source: &Pixels,
    size: (u32, u32),
    block: PixelRect,
    force_frosted: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Patch, Error> {
    if cancelled() {
        return Err(Error::Cancelled);
    }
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
    let allocate = || pixels::reserve(area * 4).ok_or(Error::Budget);
    let mut field = Field::sample(source, size, rect);
    let center = (block.x + block.width / 2, block.y + block.height / 2);
    let background = field.tint();
    let mut ink = [(0u32, [0; 3]); 256];
    let center_offset = ((center.1 - rect.y) * rect.width + center.0 - rect.x) * 4;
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
    let (pixels, final_background) = if force_frosted {
        let lease = allocate()?;
        let mut patched = vec![0; area * 4];
        frost::render(source, size, rect, background, &mut patched, |original| {
            record(original, background);
        });
        let bg = color::straight(&patched[center_offset..]);
        (Pixels::from_reserved(patched, lease), bg)
    } else if field.photographic {
        // On textured backgrounds a colour threshold can mark the entire patch as
        // ink, leaving FMM no seeds. Keep the padding as context, never as a target.
        let mut mask = vec![0u8; area];
        for (y, mrow) in mask.chunks_exact_mut(rect.width).enumerate() {
            if y % 32 == 0 && cancelled() {
                return Err(Error::Cancelled);
            }
            if (block.y..block.bottom()).contains(&(rect.y + y)) {
                let start = block.x - rect.x;
                mrow[start..start + block.width].fill(1);
                for original in pairs(y).skip(start).take(block.width) {
                    record(color::straight(original), background);
                }
            }
        }
        // The solver returns the exact padded rectangle with its own lease.
        // Allocate a separate output only if we actually need the fallback.
        let pixels = match crate::magic_inpaint::inpaint_with_mask(
            source,
            size,
            rect,
            &mask,
            crate::magic_inpaint::InpaintEngine::TeleaFmm,
            cancelled,
        ) {
            Ok(fmm_patch) => fmm_patch.pixels,
            Err(crate::magic_inpaint::InpaintError::Cancelled) => return Err(Error::Cancelled),
            Err(_) => {
                use_frost = true;
                let lease = allocate()?;
                let mut patched = vec![0; area * 4];
                frost::render(source, size, rect, background, &mut patched, |_| {});
                Pixels::from_reserved(patched, lease)
            }
        };
        let bg = color::straight(&pixels[center_offset..]);
        (pixels, bg)
    } else {
        let lease = allocate()?;
        let mut patched = vec![0; area * 4];
        field.exclude_neighbor_ink(source, width, rect);
        let solid = field.is_solid(background);
        surfaces::seed(source, width, rect, background, &mut patched);
        let mut mask = vec![MASK_REACH; area];
        // Read the center in straight RGB before replacing the temporary tags
        // with premultiplied output. The center can be on an inline label.
        let center_rgb = if patched[center_offset + 3] != 0 {
            patched[center_offset..center_offset + 3]
                .try_into()
                .unwrap()
        } else if solid {
            background
        } else {
            field
                .row(rect, center.1 - rect.y)
                .nth(center.0 - rect.x)
                .unwrap()
        };
        let paper = [background[2], background[1], background[0], 255];
        let mut needs_feather = false;
        for (y, (out, mask)) in patched
            .chunks_exact_mut(rect.width * 4)
            .zip(mask.chunks_exact_mut(rect.width))
            .enumerate()
        {
            if y % 32 == 0 && cancelled() {
                return Err(Error::Cancelled);
            }
            let mut colors = field.row(rect, y);
            for ((original, dst), distance) in pairs(y).zip(out.as_chunks_mut::<4>().0).zip(mask) {
                if solid && dst[3] == 0 && original == paper {
                    *dst = paper;
                    continue;
                }
                let fitted = if solid {
                    background
                } else {
                    colors.next().unwrap()
                };
                let tagged = dst[3] != 0;
                let bg = if tagged {
                    [dst[0], dst[1], dst[2]]
                } else {
                    fitted
                };
                let rgb = color::straight(original);
                let [r, g, b] = frost::premultiply(bg, original[3]);
                *dst = [b, g, r, original[3]];
                // Also erase isolated low-contrast fringes inside confirmed faces,
                // without adding them to the replacement text colour histogram.
                if record(rgb, bg) || (tagged && rgb != bg) {
                    *distance = 0;
                } else {
                    // Distance only affects non-ink pixels that would actually
                    // change. Compare encoded bytes to include alpha rounding.
                    needs_feather |= dst[..] != *original;
                }
            }
        }
        if needs_feather {
            feather(source, width, rect, &mut patched, &mut mask, cancelled)?;
        }
        (Pixels::from_reserved(patched, lease), center_rgb)
    };
    if cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(Patch {
        rect,
        pixels,
        kind: if use_frost {
            BackdropKind::FrostedScrim
        } else {
            BackdropKind::Inpaint
        },
        background: final_background,
        ink: color::calibrate(median(ink).unwrap_or(final_background), final_background),
    })
}

fn feather(
    source: &[u8],
    width: usize,
    rect: PixelRect,
    patched: &mut [u8],
    mask: &mut [u8],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), Error> {
    dilate(mask, rect.width);
    for (y, (out, distances)) in patched
        .chunks_exact_mut(rect.width * 4)
        .zip(mask.chunks_exact(rect.width))
        .enumerate()
    {
        if y % 32 == 0 && cancelled() {
            return Err(Error::Cancelled);
        }
        let i = ((rect.y + y) * width + rect.x) * 4;
        let base = &source[i..i + rect.width * 4];
        for ((dst, orig), &d) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(base.as_chunks::<4>().0)
            .zip(distances)
        {
            match d {
                0..=2 => (),
                3 | 4 => {
                    let [b, g, r, a] = *dst;
                    let bg = color::mix(
                        [orig[0], orig[1], orig[2]],
                        [b, g, r],
                        if d == 3 { 171 } else { 85 },
                    );
                    *dst = [bg[0], bg[1], bg[2], a];
                }
                _ => *dst = *orig,
            }
        }
    }
    Ok(())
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
