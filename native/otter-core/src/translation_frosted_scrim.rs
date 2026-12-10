//! Separable rolling box blur and rounded photo scrim, operating directly on source PBGRA.
use crate::{
    translation_block_layout::PixelRect,
    translation_color_fit::{self as color, Rgb},
};

const TINT: u16 = 195; // 76 percent
const WINDOW_ALPHA: u32 = 9 * 255;
const LANE: u32 = 12;
const CHANNEL_MASK: u64 = (1 << LANE) - 1;
const CORNER: usize = 4;
type Corner = [[u16; CORNER]; CORNER];

pub(super) fn scratch_bytes(rect: PixelRect) -> usize {
    (rect.width + 2) * std::mem::size_of::<u64>()
}

pub(super) fn render(
    source: &[u8],
    size: (usize, usize),
    rect: PixelRect,
    tint: Rgb,
    output: &mut [u8],
    mut sample: impl FnMut(Rgb),
) {
    let edges = corner_coverage(rect);
    let row = |y: usize| &source[y * size.0 * 4..][..size.0 * 4];
    let mut columns = vec![0; rect.width + 2];
    for y in [
        rect.y.saturating_sub(1),
        rect.y,
        (rect.y + 1).min(size.1 - 1),
    ] {
        modify_columns(&mut columns, row(y), rect, |a, b| a + b);
    }
    for (y, output_row) in output.chunks_exact_mut(rect.width * 4).enumerate() {
        let source_y = rect.y + y;
        if y != 0 {
            modify_columns(
                &mut columns,
                row(source_y.saturating_sub(2)),
                rect,
                |a, b| a - b,
            );
            modify_columns(
                &mut columns,
                row((source_y + 1).min(size.1 - 1)),
                rect,
                |a, b| a + b,
            );
        }
        let orig = &row(source_y)[rect.x * 4..rect.right() * 4];
        let edge_y = y.min(rect.height - y - 1);
        for (x, ((dst, src), blur)) in output_row
            .chunks_exact_mut(4)
            .zip(orig.chunks_exact(4))
            .zip(columns.windows(3))
            .enumerate()
        {
            let original = color::straight(src);
            sample(original);
            let edge_x = x.min(rect.width - x - 1);
            let coverage = coverage(&edges, edge_x, edge_y);
            if coverage == 0 {
                dst.copy_from_slice(src);
                continue;
            }
            let blend = color::mix(unpack(blur[0] + blur[1] + blur[2]), tint, TINT);
            let rgb = if coverage == 256 {
                blend
            } else {
                color::mix(original, blend, coverage)
            };
            let [r, g, b] = premultiply(rgb, src[3]);
            dst.copy_from_slice(&[b, g, r, src[3]]);
        }
    }
}

#[inline]
fn pack(p: &[u8]) -> u64 {
    u64::from(p[0])
        | (u64::from(p[1]) << LANE)
        | (u64::from(p[2]) << (2 * LANE))
        | (u64::from(p[3]) << (3 * LANE))
}

fn modify_columns(columns: &mut [u64], row: &[u8], rect: PixelRect, op: impl Fn(u64, u64) -> u64) {
    let left = rect.x.saturating_sub(1) * 4;
    let right = (rect.right() * 4).min(row.len() - 4);
    let taps = std::iter::once(pack(&row[left..left + 4]))
        .chain(row[rect.x * 4..rect.right() * 4].chunks_exact(4).map(pack))
        .chain(std::iter::once(pack(&row[right..right + 4])));
    for (column, tap) in columns.iter_mut().zip(taps) {
        *column = op(*column, tap);
    }
}

#[inline]
fn unpack(packed: u64) -> Rgb {
    // Each lane holds at most 9 * 255, so packed rolling sums cannot carry across channels.
    let a = (packed >> (3 * LANE)) as u32;
    let b = (packed & CHANNEL_MASK) as u32;
    let g = ((packed >> LANE) & CHANNEL_MASK) as u32;
    let r = ((packed >> (2 * LANE)) & CHANNEL_MASK) as u32;
    match a {
        WINDOW_ALPHA => [r, g, b].map(|v| ((v + 4) / 9) as u8),
        0 => [0; 3],
        _ => [r, g, b].map(|v| ((v * 255 + a / 2) / a).min(255) as u8),
    }
}

pub(super) fn premultiply(rgb: Rgb, alpha: u8) -> Rgb {
    if alpha == 255 {
        return rgb;
    }
    rgb.map(|v| ((u16::from(v) * u16::from(alpha) + 127) / 255) as u8)
}

fn corner_coverage(rect: PixelRect) -> Corner {
    let radius = (CORNER as f32).min(rect.width.min(rect.height) as f32 * 0.5);
    std::array::from_fn(|y| {
        std::array::from_fn(|x| {
            let dx = (radius - x as f32 - 0.5).max(0.);
            let dy = (radius - y as f32 - 0.5).max(0.);
            let distance = (dx * dx + dy * dy).sqrt();
            ((radius + 0.5 - distance).clamp(0., 1.) * 256.).round() as u16
        })
    })
}

#[inline]
fn coverage(edges: &Corner, x: usize, y: usize) -> u16 {
    if x < CORNER && y < CORNER {
        edges[y][x]
    } else {
        256
    }
}
