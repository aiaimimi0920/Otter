//! Estimate original OCR strokes, independently of translation/UI contrast.
//! Map colors in immutable screenshot coordinates to the new shaped advances.
use super::{ink_distance, straight, Rgb, INK_DISTANCE};
use crate::translation_block_layout::{PixelRect, MAX_TEXT_CHARS};
use std::ops::Range;

const MAX_RUNS: usize = 16;

/// Return an observed stroke color, never a synthetic high-contrast substitute.
/// This is also called on tiny glyph cells; skip transparent or empty cells.
pub fn sample(pixels: &[u8], stride: usize, r: PixelRect, paper: Rgb) -> Option<Rgb> {
    if stride == 0
        || r.width == 0
        || r.height == 0
        || r.right() > stride
        || r.bottom() > pixels.len() / 4 / stride
    {
        return None;
    }
    let dx = r.width.div_ceil(160);
    let dy = r.height.div_ceil(32);
    let mut strokes = Vec::new();
    for (row, y) in (r.y..r.bottom()).step_by(dy).enumerate() {
        // Stagger the bounded grid so a row of thin regular stems isn't skipped.
        for x in (r.x + row % dx..r.right()).step_by(dx) {
            let i = (y * stride + x) * 4;
            let p = &pixels[i..i + 4];
            if p[3] != 0 {
                let rgb = straight(p);
                if ink_distance(rgb, paper) >= INK_DISTANCE {
                    strokes.push(rgb);
                }
            }
        }
    }
    if strokes.len() < 2 {
        return None;
    }
    // The most extreme single pixel can be a speck or a subpixel-AA fringe.
    // Choose a real representative near the median of high-coverage strokes,
    // not independent darkest channels spliced from gray type and a green link.
    let cut = strokes.len().saturating_sub((strokes.len() / 6).max(3));
    strokes.select_nth_unstable_by_key(cut, |&p| ink_distance(p, paper));
    let solid = &mut strokes[cut..];
    let mid = solid.len() / 2;
    let median = std::array::from_fn(|c| solid.select_nth_unstable_by_key(mid, |p| p[c]).1[c]);
    solid
        .iter()
        .copied()
        .min_by_key(|&p| ink_distance(p, median))
}

struct Cell {
    units: Range<usize>,
    pixels: Range<usize>,
    sampled: Option<Option<Rgb>>,
}

// Callers supply DirectWrite's scaled UTF-16 boundaries. A missing boundary
// inside a ligature or surrogate pair must never introduce a color seam.
fn cells<E>(units: &[u16], edge: impl Fn(usize) -> Result<Option<f32>, E>) -> Result<Vec<Cell>, E> {
    let mut cells = Vec::new();
    let (mut start, mut left) = (0, 0);
    for end in 1..=units.len() {
        if matches!(units.get(end), Some(0xdc00..=0xdfff)) {
            continue;
        }
        let Some(x) = edge(end)? else { continue };
        let right = x.round() as usize;
        if !x.is_finite() || right < left {
            return Ok(Vec::new());
        }
        if right > left {
            cells.push(Cell {
                units: start..end,
                pixels: left..right,
                sampled: None,
            });
            left = right;
        }
        start = end;
    }
    Ok(cells)
}

fn whitespace(unit: u16) -> bool {
    char::from_u32(u32::from(unit)).is_some_and(char::is_whitespace)
}

fn source_index(old: &[u16], new: &[u16]) -> impl Fn(usize) -> usize {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let removed = old.len() - suffix - prefix;
    let added = new.len() - suffix - prefix;
    let caret = if prefix != 0 && !whitespace(old[prefix - 1]) {
        prefix - 1
    } else {
        prefix.min(old.len().saturating_sub(1))
    };
    move |at| {
        if at < prefix {
            at
        } else if at >= prefix + added {
            at - added + removed
        } else if removed == 0 {
            // A pure insertion continues the preceding run. At line start or
            // after a space, prefer the word on the right of the caret.
            caret
        } else {
            prefix + (at - prefix) * removed / added
        }
    }
}

fn local_ink(
    old: &[u16],
    cells: &mut [Cell],
    at: usize,
    sample: &impl Fn(Range<usize>) -> Option<Rgb>,
) -> Option<Rgb> {
    let index = cells.partition_point(|c| c.units.end <= at);
    for offset in [0, -1, 1, -2, 2] {
        let Some(cell) = index
            .checked_add_signed(offset)
            .and_then(|i| cells.get_mut(i))
        else {
            continue;
        };
        if whitespace(old[cell.units.start]) {
            continue;
        }
        let span = &cell.pixels;
        let color = cell.sampled.get_or_insert_with(|| {
            // OCR bounds and font metrics can disagree by a few pixels. Don't
            // let a neighboring word dominate an estimate at a color change.
            let inset = span.len() / 8;
            sample(span.start + inset..span.end - inset)
        });
        if color.is_some() {
            return *color;
        }
    }
    None
}

/// Clip colors only within the ink band; the preserved raster on either side
/// never needs sampling. The output partitions the entire band or is empty
/// when the renderer should fall back to the line's own source ink.
pub fn runs<E>(
    old: &[u16],
    new: &[u16],
    band: &Range<usize>,
    old_edge: impl Fn(usize) -> Result<Option<f32>, E>,
    new_edge: impl Fn(usize) -> Result<Option<f32>, E>,
    sample: impl Fn(Range<usize>) -> Option<Rgb>,
) -> Result<Vec<(Range<usize>, Rgb)>, E> {
    if old.is_empty()
        || new.is_empty()
        || band.is_empty()
        || old == new
        || old.len().max(new.len()) > MAX_TEXT_CHARS * 2
    {
        return Ok(Vec::new());
    }
    let mut original = cells(old, old_edge)?;
    let source = source_index(old, new);
    let mut runs: Vec<(Range<usize>, Rgb)> = Vec::new();
    for cell in cells(new, new_edge)? {
        let span = cell.pixels;
        if !band.contains(&(span.start + span.len() / 2)) || whitespace(new[cell.units.start]) {
            continue;
        }
        let Some(ink) = local_ink(old, &mut original, source(cell.units.start), &sample) else {
            continue;
        };
        let mut begin = band.start;
        if let Some((previous, color)) = runs.last_mut() {
            if color.iter().zip(ink).all(|(a, b)| a.abs_diff(b) <= 20) {
                continue;
            }
            begin = span.start;
            previous.end = begin;
        }
        runs.push((begin..band.end, ink));
        // Bound draw calls even on photographic or deliberately noisy input.
        if runs.len() == MAX_RUNS {
            break;
        }
    }
    Ok(runs)
}

#[cfg(test)]
#[path = "translation_ocr_ink_fit_tests.rs"]
mod tests;
