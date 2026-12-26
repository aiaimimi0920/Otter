//! 3-state panoramic output composer (`MaxCompleteRect`, `FullEnvelopeTransparent`,
//! `FullEnvelopeBackgroundFill`) with Keep-Ends sticky-band invariant, 2-pass FAB backfill,
//! and downsampled live 2D minimap rendering.
use super::{
    spatial::{self, coverage},
    sticky::{chrome::PanChrome, sidebar::Layout, StickyMask},
    Error, SpatialComposite, SpatialFrame,
};
use crate::{pixels::Pixels, wave3_prefs::PanoramicCropMode};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const MAX_PANORAMIC_PIXELS: u64 = 64 * 1024 * 1024;
pub(super) const MINIMAP_MAX_SIDE: u32 = 220;

#[path = "long_capture_minimap.rs"]
pub(super) mod minimap;
#[path = "long_capture_raster.rs"]
mod raster;
#[path = "long_capture_seam.rs"]
mod seam;
pub use minimap::{Evidence, Exposure};
pub use minimap::{PreviewDetail, PreviewZoom, ZoomWindow};
pub use raster::Raster;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Empty,
    Partial,
    Full,
}

#[derive(Clone, Debug)]
pub struct PanoramicMinimap {
    pub image: SpatialComposite,
    pub detail: Option<PreviewDetail>,
    pub envelope_size: (u32, u32),
    pub max_rect: (u32, u32, u32, u32),
    pub active_viewport: (i64, i64, u32, u32),
    pub coverage_pct: u8,
    pub exposure: Exposure,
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
    let plan = Raster::new(frames, sticky, crop_mode, cancel)?;
    render(&plan, plan.top, plan.height, true, cancel).map(|r| r.0)
}

fn render(
    plan: &Raster<'_>,
    top: i64,
    height: u32,
    finish: bool,
    cancel: &AtomicBool,
) -> Result<(SpatialComposite, u64), Error> {
    let (env_left, env_top, env_right, env_bottom) = plan.edges;
    let (frames, sticky, layout) = (plan.frames, plan.sticky, &plan.layout);
    let (left, width) = (plan.left, plan.width);
    let mut provisional = 0u64;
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
        let rail = sticky.rails.get(index).copied().flatten();
        let floating = sticky.floating.get(index).and_then(Option::as_deref);
        let side = sticky.sidebars.get(index).copied().flatten();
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
        let cut = plan.cuts.get(index).copied().flatten();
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
                && !cut.is_some_and(|s| !s.vertical() || s.contains(0, ly))
                && (row + 4 >= sy1 - sy0
                    || covered[if reverse_y { line - 4 } else { line + 4 }] == Row::Full)
            {
                continue;
            }
            let chrome = plan.chrome.row(frames, index, gy);
            if chrome
                .as_ref()
                .is_some_and(|r| r.start <= sx0 && r.end >= sx1)
            {
                continue;
            }
            let dst_row = line * stride;
            let src_bytes = item.frame.span(0, fw, ly);
            let mut full = sx0 == left && sx1 == right && chrome.is_none();
            // A retained toolbar is a single surface. A sidebar or the FAB
            // halo must not punch holes through its border or icons.
            let edge = ly < bands.top || ly >= fh.saturating_sub(bands.bottom);
            let sidebar = if edge { None } else { layout.row(index, gy) };
            // A sparse repaint can be masked even when this frame has no
            // fixed sidebar. Its background is not proof of document coverage.
            let deferred = matches!(sidebar, Some((_, None)))
                && !(index >= tail_start && side.is_some() && side == tail);
            if (strip || (edge && full && fw == width && !rail.is_some_and(|r| r.browser())))
                && !deferred
                && chrome.is_none()
                && covered[line] == Row::Empty
            {
                let dst = &mut pixels[dst_row..dst_row + stride];
                dst.copy_from_slice(&src_bytes);
                if let Some((column, retained)) = sidebar {
                    let lo = column.lo as usize * 4;
                    let hi = column.hi as usize * 4;
                    if let Some(row) = retained {
                        dst[lo..hi].copy_from_slice(&row[lo..hi]);
                    } else {
                        provisional += u64::from(column.hi - column.lo);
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
                if chrome.as_ref().is_some_and(|r| r.contains(&gx)) {
                    continue;
                }
                let lx = (gx - item.x) as u32;
                let di = dst_row + (gx - left) as usize * 4;
                let feather = if pixels[di + 3] != 0 && !cut.is_some_and(|s| s.contains(lx, ly)) {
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
                if let Some((_, retained)) =
                    sidebar.as_ref().filter(|(column, _)| column.contains(lx))
                {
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
                let si = lx as usize * 4;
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

    // Count original observations BEFORE fallback. Geometric holes, repeated
    // dock backgrounds and concealed pixels are not independent evidence.
    // Streaming bands discard the count (and include overlapping halos).
    if finish {
        for (line, row) in covered.iter().zip(pixels.chunks_exact(stride)) {
            if *line != Row::Full {
                check(cancel)?;
                provisional += row.chunks_exact(4).filter(|p| p[3] == 0).count() as u64;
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
                    let chrome = plan.chrome.row(frames, index, gy);
                    let side = layout.column(index, gy);
                    let src_bytes = item.frame.span(0, fw, ly);
                    for gx in sx0..sx1 {
                        let lx = (gx - item.x) as u32;
                        let di = dst_row + (gx - left) as usize * 4;
                        if pixels[di + 3] != 0 || chrome.as_ref().is_some_and(|r| r.contains(&gx)) {
                            continue;
                        }
                        let si = lx as usize * 4;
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
                    if sx0 == left && sx1 == right && chrome.is_none() {
                        covered[line] = Row::Full;
                    }
                }
            }
        }
    }

    if let Some(snapshots) = plan.snapshots {
        snapshots.paint(
            frames,
            (sticky, layout, &plan.chrome),
            (left, top, width, height),
            (width, height),
            &mut pixels,
            cancel,
        )?;
    }
    if finish && plan.fill {
        let fill = sample_outer_background(&pixels, width, height);
        for px in pixels.chunks_exact_mut(4) {
            if px[3] == 0 {
                px[..3].copy_from_slice(&fill);
                px[3] = 255;
            }
        }
    }
    check(cancel)?;
    Ok((
        SpatialComposite {
            width,
            height,
            x: left,
            y: top,
            pixels: Pixels::from_reserved(pixels, lease),
        },
        provisional,
    ))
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
    render_preview(frames, sticky, active_viewport, loop_closed, None, cancel)
}

pub(super) fn render_preview(
    frames: &[SpatialFrame],
    sticky: &StickyMask,
    active_viewport: (i64, i64, u32, u32),
    loop_closed: bool,
    snapshots: Option<&super::exposure::Snapshots>,
    cancel: &AtomicBool,
) -> Result<PanoramicMinimap, Error> {
    let (left, top, full_w, full_h) = spatial::bounds(frames, cancel)?;
    let max_rect = coverage::largest(frames, left, top, cancel)?;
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
    let exposure = minimap::sample_rows(
        frames,
        sticky,
        snapshots,
        (left, top, full_w, full_h),
        ZoomWindow::whole(mw, mh),
        &mut pixels,
        cancel,
    )?;
    let total = u64::from(mw) * u64::from(mh);
    let coverage_pct = (u64::from(exposure.observed) * 100 / total) as u8;
    let has_holes =
        u64::from(max_rect.2) * u64::from(max_rect.3) < u64::from(full_w) * u64::from(full_h);
    Ok(PanoramicMinimap {
        detail: None,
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
        exposure,
        has_holes,
        sticky_detected: sticky.has_any(),
        loop_closed,
        frame_count: frames.len(),
    })
}
