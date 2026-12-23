//! 3-state panoramic output composer (`MaxCompleteRect`, `FullEnvelopeTransparent`,
//! `FullEnvelopeBackgroundFill`) with Keep-Ends sticky-band invariant, 2-pass FAB backfill,
//! and downsampled live 2D minimap rendering.
use super::{
    spatial::{self, coverage},
    sticky::{sidebar::Layout, StickyMask},
    Error, SpatialComposite, SpatialFrame,
};
use crate::{pixels::Pixels, wave3_prefs::PanoramicCropMode};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const MAX_PANORAMIC_PIXELS: u64 = 64 * 1024 * 1024;
pub(super) const MINIMAP_MAX_SIDE: u32 = 220;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Empty,
    Partial,
    Full,
}

#[derive(Clone, Debug)]
pub struct PanoramicMinimap {
    pub image: SpatialComposite,
    pub envelope_size: (u32, u32),
    pub max_rect: (u32, u32, u32, u32),
    pub active_viewport: (i64, i64, u32, u32),
    pub coverage_pct: u8,
    pub has_holes: bool,
    pub sticky_detected: bool,
    pub loop_closed: bool,
    pub frame_count: usize,
}

impl PanoramicMinimap {
    pub fn output_rect(&self, mode: PanoramicCropMode) -> (u32, u32, u32, u32) {
        match mode {
            PanoramicCropMode::MaxCompleteRect => self.max_rect,
            _ => (0, 0, self.envelope_size.0, self.envelope_size.1),
        }
    }

    pub fn sampled_background(&self) -> [u8; 3] {
        sample_outer_background(&self.image.pixels, self.image.width, self.image.height)
    }
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Compose frames enforcing:
/// - Keep-Ends invariant for sticky edge bands (top kept once from min_y, bottom from max_y, etc.).
/// - 2-pass FAB backfill (pass 1 writes non-FAB pixels; pass 2 fills any remaining holes from any frame).
/// - All 3 user-confirmed finish crop modes (`MaxCompleteRect`, `FullEnvelopeTransparent`, `FullEnvelopeBackgroundFill`).
pub fn compose_panoramic(
    frames: &[SpatialFrame],
    sticky: &StickyMask,
    crop_mode: PanoramicCropMode,
    cancel: &AtomicBool,
) -> Result<SpatialComposite, Error> {
    let (env_left, env_top, env_w, env_h) = spatial::bounds(frames, cancel)?;
    let env_right = env_left + i64::from(env_w);
    let env_bottom = env_top + i64::from(env_h);
    let (crop_x, crop_y, width, height) = match crop_mode {
        PanoramicCropMode::MaxCompleteRect => coverage::largest(frames, env_left, env_top, cancel)?,
        PanoramicCropMode::FullEnvelopeTransparent
        | PanoramicCropMode::FullEnvelopeBackgroundFill => (0, 0, env_w, env_h),
    };
    if u64::from(width) * u64::from(height) > MAX_PANORAMIC_PIXELS {
        return Err(Error::OutputLimit);
    }
    let left = env_left + i64::from(crop_x);
    let top = env_top + i64::from(crop_y);
    let right = left + i64::from(width);
    let bottom = top + i64::from(height);
    let len = super::output_bytes(width, height)?;
    let mut lease = crate::pixels::reserve(len).ok_or(Error::Budget)?;
    check(cancel)?;
    let mut pixels = Vec::<u8>::new();
    pixels.try_reserve_exact(len).map_err(|_| Error::Budget)?;
    if !lease.grow_to(pixels.capacity()) {
        return Err(Error::Budget);
    }
    pixels.resize(len, 0);
    let stride = width as usize * 4;
    // A fully covered scanline needs no more per-pixel mask queries. Keep
    // the four rows beside an open edge for the existing feather pass.
    let _rows = crate::pixels::reserve(height as usize * std::mem::size_of::<Row>())
        .ok_or(Error::Budget)?;
    let mut covered = vec![Row::Empty; height as usize];
    // A continuously docked column at the end of the sequence has no later
    // unmasked source. Only that suffix can fill new paper in the first pass.
    let layout = Layout::new(frames, sticky, cancel)?;
    let tail = sticky.sidebars.get(frames.len() - 1).copied().flatten();
    let tail_start = sticky
        .sidebars
        .iter()
        .rposition(|s| *s != tail)
        .map_or(0, |i| i + 1);

    // Pass 1: Write non-FAB content obeying Keep-Ends invariant for sticky edge bands.
    for (index, item) in frames.iter().enumerate() {
        check(cancel)?;
        let view = sticky.geometry(index);
        let bands = view.bands;
        let (fw, fh) = item.frame.dimensions();
        let at_top = item.y == env_top;
        let at_bot = item.y + i64::from(fh) == env_bottom;
        let at_left = item.x == env_left;
        let at_right = item.x + i64::from(fw) == env_right;

        let rows = view.body_rows(fh, at_top, at_bot);
        let local_x0 = if at_left { 0 } else { bands.left };
        let local_x1 = if at_right {
            fw
        } else {
            fw.saturating_sub(bands.right)
        };

        let sx0 = (item.x + i64::from(local_x0)).max(left);
        let sx1 = (item.x + i64::from(local_x1)).min(right);
        let sy0 = (item.y + i64::from(rows.start)).max(top);
        let sy1 = (item.y + i64::from(rows.end)).min(bottom);
        if sx0 >= sx1 || sy0 >= sy1 {
            continue;
        }
        let src_bytes = item.frame.bytes();
        let rail = sticky.rails.get(index).copied().flatten();
        let floating = sticky.floating.get(index).and_then(Option::as_deref);
        let side = sticky.sidebars.get(index).copied().flatten();
        let src_stride = fw as usize * 4;
        let strip = fw == width
            && sx0 == left
            && sx1 == right
            && rail.is_none()
            && floating.is_none()
            && !view.has_fab()
            && (side.is_none() || (index >= tail_start && side == tail));
        // Scan towards the new edge, so lookahead still sees the previous coverage
        // even for a leftward/upward scroll. No extra full-size alpha plane.
        let previous = &frames[index.saturating_sub(1)];
        let reverse_x = item.x < previous.x;
        let reverse_y = item.y < previous.y;
        let dx = if reverse_x { -4isize } else { 4 };
        let dy = if reverse_y {
            -(stride as isize)
        } else {
            stride as isize
        };
        for row in 0..sy1 - sy0 {
            let gy = if reverse_y { sy1 - 1 - row } else { sy0 + row };
            check(cancel)?;
            let ly = (gy - item.y) as u32;
            let line = (gy - top) as usize;
            if covered[line] == Row::Full
                && (row + 4 >= sy1 - sy0
                    || covered[if reverse_y { line - 4 } else { line + 4 }] == Row::Full)
            {
                continue;
            }
            let dst_row = line * stride;
            let src_row = ly as usize * src_stride;
            let mut full = sx0 == left && sx1 == right;
            // A retained toolbar is a single surface. A sidebar or the FAB
            // halo must not punch holes through its border or icons.
            let edge = ly < bands.top || ly >= fh.saturating_sub(bands.bottom);
            let sidebar = if edge { None } else { layout.row(index, gy) };
            if (strip || (edge && full && fw == width && !rail.is_some_and(|r| r.browser())))
                && covered[line] == Row::Empty
            {
                let dst = &mut pixels[dst_row..dst_row + stride];
                dst.copy_from_slice(&src_bytes[src_row..src_row + stride]);
                if let Some((column, retained)) = sidebar {
                    let lo = column.lo as usize * 4;
                    let hi = column.hi as usize * 4;
                    if let Some(row) = retained {
                        dst[lo..hi].copy_from_slice(&row[lo..hi]);
                    } else {
                        let [b, g, r] = column.bg;
                        dst[lo..hi].as_chunks_mut::<4>().0.fill([b, g, r, 255]);
                    }
                }
                // Source alpha can be undefined in desktop captures.
                for px in dst.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                covered[line] = Row::Full;
                continue;
            }
            for col in 0..sx1 - sx0 {
                let gx = if reverse_x { sx1 - 1 - col } else { sx0 + col };
                let lx = (gx - item.x) as u32;
                let di = dst_row + (gx - left) as usize * 4;
                let feather = if pixels[di + 3] != 0 {
                    let open = |step: isize| pixels[(di as isize + 4 * step) as usize + 3] == 0;
                    if col + 4 < sx1 - sx0 && open(dx) {
                        Some(dx)
                    } else if row + 4 < sy1 - sy0 && open(dy) {
                        Some(dy)
                    } else {
                        continue;
                    }
                } else {
                    None
                };
                if rail.is_some_and(|r| r.browser() && r.background(lx, ly).is_some()) {
                    if feather.is_none() {
                        full = false;
                    }
                    continue;
                }
                if let Some((_, retained)) = sidebar.filter(|(column, _)| column.contains(lx)) {
                    if let Some(row) = retained {
                        let si = lx as usize * 4;
                        pixels[di..di + 3].copy_from_slice(&row[si..si + 3]);
                        pixels[di + 3] = 255;
                    } else if feather.is_none() {
                        full = false;
                    }
                    continue;
                }
                if !edge
                    && (view.is_fab_pixel(lx, ly)
                        || rail.is_some_and(|r| r.background(lx, ly).is_some())
                        || floating.is_some_and(|m| m.at(lx, ly).is_some()))
                {
                    if feather.is_none() {
                        full = false;
                    }
                    continue;
                }
                let si = src_row + lx as usize * 4;
                if let Some(step) = feather {
                    // Feather the old frame's last four covered pixels, not its entire
                    // overlap. Strong differences are likely moving text or sticky chrome.
                    if (0..3).all(|c| pixels[di + c].abs_diff(src_bytes[si + c]) <= 12) {
                        let distance = (1..=4)
                            .find(|&i| pixels[(di as isize + i * step) as usize + 3] == 0)
                            .unwrap_or(4);
                        let weight = distance as u16;
                        for c in 0..3 {
                            pixels[di + c] = ((u16::from(pixels[di + c]) * weight
                                + u16::from(src_bytes[si + c]) * (5 - weight)
                                + 2)
                                / 5) as u8;
                        }
                    }
                    continue;
                }
                pixels[di..di + 3].copy_from_slice(&src_bytes[si..si + 3]);
                pixels[di + 3] = 255;
            }
            if full {
                covered[line] = Row::Full;
            } else if covered[line] == Row::Empty {
                covered[line] = Row::Partial;
            }
        }
    }

    // A corner of a 2D sweep may only be covered by a masked band or FAB.
    if sticky.has_any() {
        // Prefer a genuine edge frame over the internal footer of an older
        // frame when no sample ever exposed the pixels under the last FAB.
        // Defer interior toolbars until every actual body sample has had a
        // chance, including masked pixels in otherwise blank paragraphs.
        for edges_only in [false, true] {
            if edges_only && covered.iter().all(|v| *v == Row::Full) {
                break;
            }
            for (index, item) in frames.iter().enumerate().rev() {
                let rail = sticky.rails.get(index).copied().flatten();
                let floating = sticky.floating.get(index).and_then(Option::as_deref);
                check(cancel)?;
                let (fw, fh) = item.frame.dimensions();
                let rows = sticky.geometry(index).body_rows(
                    fh,
                    item.y == env_top,
                    item.y + i64::from(fh) == env_bottom,
                );
                let sx0 = item.x.max(left);
                let sx1 = (item.x + i64::from(fw)).min(right);
                let sy0 = item.y.max(top);
                let sy1 = (item.y + i64::from(fh)).min(bottom);
                if sx0 >= sx1 || sy0 >= sy1 {
                    continue;
                }
                let src_bytes = item.frame.bytes();
                let src_stride = fw as usize * 4;
                for gy in sy0..sy1 {
                    check(cancel)?;
                    let line = (gy - top) as usize;
                    if covered[line] == Row::Full {
                        continue;
                    }
                    let ly = (gy - item.y) as u32;
                    if rows.contains(&ly) == edges_only {
                        continue;
                    }
                    let dst_row = (gy - top) as usize * stride;
                    let side = layout.column(index, gy);
                    let src_row = ly as usize * src_stride;
                    for gx in sx0..sx1 {
                        let lx = (gx - item.x) as u32;
                        let di = dst_row + (gx - left) as usize * 4;
                        if pixels[di + 3] != 0 {
                            continue;
                        }
                        let si = src_row + lx as usize * 4;
                        if let Some(bg) = side
                            .filter(|s| s.contains(lx))
                            .map(|s| s.bg)
                            .or_else(|| rail.and_then(|r| r.background(lx, ly)))
                            .or_else(|| floating?.at(lx, ly)?)
                        {
                            pixels[di..di + 3].copy_from_slice(&bg);
                        } else {
                            pixels[di..di + 3].copy_from_slice(&src_bytes[si..si + 3]);
                        }
                        pixels[di + 3] = 255;
                    }
                    if sx0 == left && sx1 == right {
                        covered[line] = Row::Full;
                    }
                }
            }
        }
    }

    if crop_mode == PanoramicCropMode::FullEnvelopeBackgroundFill {
        let fill = sample_outer_background(&pixels, width, height);
        for px in pixels.chunks_exact_mut(4) {
            if px[3] == 0 {
                px[..3].copy_from_slice(&fill);
                px[3] = 255;
            }
        }
    }
    check(cancel)?;
    Ok(SpatialComposite {
        width,
        height,
        x: left,
        y: top,
        pixels: Pixels::from_reserved(pixels, lease),
    })
}

fn sample_outer_background(pixels: &[u8], w: u32, h: u32) -> [u8; 3] {
    let (mut bs, mut gs, mut rs) = (Vec::new(), Vec::new(), Vec::new());
    let stride = w as usize * 4;
    let mut push = |x: u32, y: u32| {
        let i = y as usize * stride + x as usize * 4;
        if pixels[i + 3] == 255 {
            bs.push(pixels[i]);
            gs.push(pixels[i + 1]);
            rs.push(pixels[i + 2]);
        }
    };
    let sx = (w / 64).max(1);
    let sy = (h / 64).max(1);
    let mut x = 0;
    while x < w {
        push(x, 0);
        if h > 1 {
            push(x, h - 1);
        }
        x += sx;
    }
    let mut y = 1;
    while y < h.saturating_sub(1) {
        push(0, y);
        if w > 1 {
            push(w - 1, y);
        }
        y += sy;
    }
    if bs.is_empty() {
        return [18, 12, 9]; // #090C12 dark fallback in BGR.
    }
    bs.sort_unstable();
    gs.sort_unstable();
    rs.sort_unstable();
    let mid = bs.len() / 2;
    [bs[mid], gs[mid], rs[mid]]
}

/// Render a fast downsampled 2D coverage minimap directly from positioned source frames.
pub fn render_minimap(
    frames: &[SpatialFrame],
    sticky: &StickyMask,
    active_viewport: (i64, i64, u32, u32),
    loop_closed: bool,
    cancel: &AtomicBool,
) -> Result<PanoramicMinimap, Error> {
    let (left, top, full_w, full_h) = spatial::bounds(frames, cancel)?;
    let max_rect = coverage::largest(frames, left, top, cancel)?;
    let layout = Layout::new(frames, sticky, cancel)?;
    let edge = full_w.max(full_h).max(1);
    let mw = ((u64::from(full_w) * u64::from(MINIMAP_MAX_SIDE)) / u64::from(edge))
        .clamp(1, u64::from(full_w)) as u32;
    let mh = ((u64::from(full_h) * u64::from(MINIMAP_MAX_SIDE)) / u64::from(edge))
        .clamp(1, u64::from(full_h)) as u32;
    let len = (mw as usize) * (mh as usize) * 4;
    let mut lease = crate::pixels::reserve(len).ok_or(Error::Budget)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).map_err(|_| Error::Budget)?;
    if !lease.grow_to(pixels.capacity()) {
        return Err(Error::Budget);
    }
    pixels.resize(len, 0);
    let mut covered = 0u64;
    let total = u64::from(mw) * u64::from(mh);
    for my in 0..mh {
        check(cancel)?;
        let sy = top + ((u64::from(my) * 2 + 1) * u64::from(full_h) / (u64::from(mh) * 2)) as i64;
        for mx in 0..mw {
            let sx =
                left + ((u64::from(mx) * 2 + 1) * u64::from(full_w) / (u64::from(mw) * 2)) as i64;
            let di = (my as usize * mw as usize + mx as usize) * 4;
            let mut fallback = None;
            for (index, item) in frames.iter().enumerate() {
                let fx = sx - item.x;
                let fy = sy - item.y;
                if fx >= 0
                    && fy >= 0
                    && fx < i64::from(item.frame.width)
                    && fy < i64::from(item.frame.height)
                {
                    let si = (fy as usize * item.frame.width as usize + fx as usize) * 4;
                    let rgb: [u8; 3] = item.frame.bytes()[si..si + 3].try_into().unwrap();
                    let view = sticky.geometry(index);
                    let bands = view.bands;
                    let fh = item.frame.height;
                    let rows = view.body_rows(
                        fh,
                        item.y == top,
                        item.y + i64::from(fh) == top + i64::from(full_h),
                    );
                    if !rows.contains(&(fy as u32)) {
                        fallback.get_or_insert(rgb);
                        continue;
                    }
                    let rail = sticky.rails.get(index).copied().flatten();
                    if let Some(bg) = rail
                        .filter(|r| r.browser())
                        .and_then(|r| r.background(fx as u32, fy as u32))
                    {
                        fallback = Some(bg);
                        continue;
                    }
                    if fy < i64::from(bands.top) || fy >= i64::from(fh.saturating_sub(bands.bottom))
                    {
                        fallback = Some(rgb);
                        break;
                    }
                    if let Some((column, retained)) = layout
                        .row(index, sy)
                        .filter(|(column, _)| column.contains(fx as u32))
                    {
                        if let Some(row) = retained {
                            let i = fx as usize * 4;
                            fallback = Some(row[i..i + 3].try_into().unwrap());
                            break;
                        }
                        fallback = Some(column.bg);
                        continue;
                    }
                    if let Some(bg) = rail.and_then(|r| r.background(fx as u32, fy as u32)) {
                        fallback = Some(bg);
                        continue;
                    }
                    if let Some(fill) = sticky
                        .floating
                        .get(index)
                        .and_then(Option::as_deref)
                        .and_then(|m| m.at(fx as u32, fy as u32))
                    {
                        fallback = Some(fill.unwrap_or(rgb));
                        continue;
                    }
                    let masked = view.is_fab_pixel(fx as u32, fy as u32)
                        || (item.x != left && fx < i64::from(bands.left))
                        || (item.x + i64::from(item.frame.width) != left + i64::from(full_w)
                            && fx >= i64::from(item.frame.width.saturating_sub(bands.right)));
                    if !masked {
                        fallback = Some(rgb);
                        break;
                    }
                    fallback = Some(rgb);
                }
            }
            if let Some(rgb) = fallback {
                pixels[di..di + 3].copy_from_slice(&rgb);
                pixels[di + 3] = 255;
                covered += 1;
            }
        }
    }
    let coverage_pct = ((covered * 100) / total.max(1)).min(100) as u8;
    let has_holes =
        u64::from(max_rect.2) * u64::from(max_rect.3) < u64::from(full_w) * u64::from(full_h);
    Ok(PanoramicMinimap {
        image: SpatialComposite {
            width: mw,
            height: mh,
            x: left,
            y: top,
            pixels: Pixels::from_reserved(pixels, lease),
        },
        envelope_size: (full_w, full_h),
        max_rect,
        active_viewport,
        coverage_pct,
        has_holes,
        sticky_detected: sticky.has_any(),
        loop_closed,
        frame_count: frames.len(),
    })
}
