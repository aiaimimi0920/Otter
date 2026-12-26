//! Project source spans onto thumbnail scanlines. Visit exposures in order so
//! the first unobscured sample wins, without searching all frames per pixel.
use super::{check, AtomicBool, Error, Layout, SpatialFrame, StickyMask};

#[path = "long_capture_preview_zoom.rs"]
mod zoom;
pub use zoom::{PreviewDetail, PreviewZoom, ZoomWindow};

fn center(i: u32, extent: u32, samples: u32) -> i64 {
    (u64::from(i * 2 + 1) * u64::from(extent) / u64::from(samples * 2)) as i64
}

/// Evidence is separate from display alpha. This bounded document grid is rebuilt
/// after mask revisions, crop movements and retraces, never upscaled as pixel proof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Evidence {
    #[default]
    Unseen,
    // Intentionally suppressed duplicate dock/scrollbar. This is not an
    // observation, but sampling the same screen position cannot recover it.
    Suppressed,
    Provisional,
    Retained,
    Exposed,
}

#[derive(Clone, Debug, Default)]
pub struct Exposure {
    pub grid: Vec<Evidence>,
    pub pending: u32,
    pub active_pending: u32,
    pub observed: u32,
}

pub(in crate::long_capture) fn sample_rows(
    frames: &[SpatialFrame],
    sticky: &StickyMask,
    snapshots: Option<&crate::long_capture::exposure::Snapshots>,
    (left, top, width, height): (i64, i64, u32, u32),
    window: ZoomWindow,
    pixels: &mut [u8],
    cancel: &AtomicBool,
) -> Result<Exposure, Error> {
    let layout = Layout::new(frames, sticky, cancel)?;
    let chrome = super::PanChrome::new(frames, sticky);
    let [mw, mh] = window.size;
    let [ox, oy] = window.offset;
    let [sw, sh] = window.scaled;
    let xs: Vec<_> = (0..mw).map(|x| left + center(ox + x, width, sw)).collect();
    // bounds() has validated all frame endpoints and capped the frame count.
    let spans: Vec<_> = frames
        .iter()
        .map(|item| {
            let first = xs.partition_point(|&x| x < item.x);
            let end = xs.partition_point(|&x| x < item.x + i64::from(item.frame.width));
            first..end
        })
        .collect();
    let clean = !sticky.has_any();
    let mut coverage = Exposure {
        grid: vec![Evidence::Unseen; (mw * mh) as usize],
        ..Default::default()
    };
    let active = frames.last().ok_or(Error::Empty)?;
    let (aw, ah) = active.frame.dimensions();
    let mut first = 0;
    for (my, dst) in pixels.chunks_exact_mut(mw as usize * 4).enumerate() {
        check(cancel)?;
        let sy = top + center(oy + my as u32, height, sh);
        let states = &mut coverage.grid[my * mw as usize..(my + 1) * mw as usize];
        let mut remaining = mw;
        let line = dst.as_chunks_mut::<4>().0;
        // Sample rows never move upwards, even on a reverse scroll or revisit.
        while first < frames.len() && frames[first].y + i64::from(frames[first].frame.height) <= sy
        {
            first += 1;
        }
        for (index, item) in frames.iter().enumerate().skip(first) {
            let (fw, fh) = item.frame.dimensions();
            if sy < item.y || sy >= item.y + i64::from(fh) || spans[index].is_empty() {
                continue;
            }
            let fy = (sy - item.y) as u32;
            let duplicate = chrome.row(frames, index, sy);
            if clean && remaining == mw && spans[index].len() == line.len() && duplicate.is_none() {
                // The first unobstructed view owns the entire scanline. Reuse
                // contiguous source runs, including across archived tile edges.
                let mut start = 0;
                let mut run = item.frame.run(0, fy);
                for (&sx, out) in xs.iter().zip(line.iter_mut()) {
                    let x = (sx - item.x) as usize;
                    if (x - start) * 4 >= run.len() {
                        start = x;
                        run = item.frame.run(x as u32, fy);
                    }
                    let i = (x - start) * 4;
                    *out = [run[i], run[i + 1], run[i + 2], 255];
                }
                states.fill(Evidence::Exposed);
                remaining = 0;
                break;
            }
            let view = sticky.geometry(index);
            let bands = view.bands;
            let body = view
                .body_rows(
                    fh,
                    item.y == top,
                    item.y + i64::from(fh) == top + i64::from(height),
                )
                .contains(&fy);
            let edge = fy < bands.top || fy >= fh.saturating_sub(bands.bottom);
            let sidebar = if clean || edge || !body {
                None
            } else {
                layout.row(index, sy)
            };
            let rail = sticky.rails.get(index).copied().flatten();
            let floating = sticky.floating.get(index).and_then(Option::as_deref);
            for x in spans[index].clone() {
                if matches!(states[x], Evidence::Retained | Evidence::Exposed)
                    || duplicate.as_ref().is_some_and(|r| r.contains(&xs[x]))
                {
                    continue;
                }
                let fx = (xs[x] - item.x) as u32;
                let i = fx as usize * 4;
                let read = |row: &[u8]| [row[i], row[i + 1], row[i + 2]];
                let rgb = item.frame.run(fx, fy)[..3].try_into().unwrap();
                let out = &mut line[x];
                // Alpha records any coverage, including a provisional fallback.
                // A later view can still replace that fallback with real ink.
                let (color, final_sample) = if clean {
                    (rgb, true)
                } else if !body {
                    if out[3] != 0 {
                        continue;
                    }
                    (rgb, false)
                } else if let Some(bg) = rail
                    .filter(|r| r.browser())
                    .and_then(|r| r.background(fx, fy))
                {
                    (bg, false)
                } else if edge {
                    (rgb, true)
                } else if let Some((column, retained)) =
                    sidebar.as_ref().filter(|(c, _)| c.contains(fx))
                {
                    (
                        retained.as_deref().map_or(column.bg, read),
                        retained.is_some(),
                    )
                } else if let Some(bg) = rail.and_then(|r| r.background(fx, fy)) {
                    (bg, false)
                } else if let Some(fill) = floating.and_then(|m| m.at(fx, fy)) {
                    (fill.unwrap_or(rgb), false)
                } else {
                    let masked = view.is_fab_pixel(fx, fy)
                        || (item.x != left && fx < bands.left)
                        || (item.x + i64::from(fw) != left + i64::from(width)
                            && fx >= fw.saturating_sub(bands.right));
                    (rgb, !masked)
                };
                *out = [color[0], color[1], color[2], 255];
                if final_sample {
                    states[x] = if edge || sidebar.as_ref().is_some_and(|(col, _)| col.contains(fx))
                    {
                        Evidence::Retained
                    } else {
                        Evidence::Exposed
                    };
                    remaining -= 1;
                } else if sidebar
                    .as_ref()
                    .is_some_and(|(col, row)| row.is_none() && col.contains(fx))
                    || rail.is_some_and(|r| r.background(fx, fy).is_some())
                {
                    states[x] = Evidence::Suppressed;
                } else {
                    states[x] = Evidence::Provisional;
                }
            }
            if remaining == 0 {
                break;
            }
        }
        coverage.observed += mw - remaining;
        if remaining != 0 && !clean {
            for (x, state) in xs.iter().zip(states) {
                if *state == Evidence::Provisional {
                    coverage.pending += 1;
                    if (active.x..active.x + i64::from(aw)).contains(x)
                        && (active.y..active.y + i64::from(ah)).contains(&sy)
                    {
                        coverage.active_pending += 1;
                    }
                }
            }
        }
    }
    if let Some(snapshots) = snapshots {
        let (x, w) = window.source_span(0, width);
        let (y, h) = window.source_span(1, height);
        snapshots.paint(
            frames,
            (sticky, &layout, &chrome),
            (left + x, top + y, w, h),
            (mw, mh),
            pixels,
            cancel,
        )?;
    }
    Ok(coverage)
}
