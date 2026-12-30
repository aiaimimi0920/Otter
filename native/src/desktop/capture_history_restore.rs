//! Full-resolution lossless pin restoration and multi-monitor screen-coordinate clamping for CaptureHistory.
use crate::{
    desktop::{capture_history_ui::View, open_image::PreparedDocument, open_job::MAX_BATCH},
    image_decode::Image,
};
use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{E_FAIL, HWND, POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::GetClientRect,
    },
};

/// Preserve `origin` verbatim when the entire pin rectangle lies within the union of connected
/// `monitors` (including cross-monitor spans); otherwise clamp into the best-overlapping or
/// nearest monitor so restored pins never appear off-screen after topology changes.
pub(in crate::desktop) fn clamp_origin_to_monitors(
    origin: [i32; 2],
    size: (u32, u32),
    monitors: &[[i32; 4]],
) -> [i32; 2] {
    let valid: Vec<[i64; 4]> = monitors
        .iter()
        .filter(|m| m[0] < m[2] && m[1] < m[3])
        .map(|m| m.map(i64::from))
        .collect();
    if valid.is_empty() {
        return origin;
    }
    let (w, h) = (i64::from(size.0.max(1)), i64::from(size.1.max(1)));
    let (x0, y0) = (i64::from(origin[0]), i64::from(origin[1]));
    let target = [x0, y0, x0 + w, y0 + h];
    if fully_covered(target, &valid) {
        return origin;
    }
    let best = valid
        .iter()
        .copied()
        .max_by(|a, b| {
            overlap_area(target, *a)
                .cmp(&overlap_area(target, *b))
                .then_with(|| distance_sq(target, *b).cmp(&distance_sq(target, *a)))
        })
        .unwrap();
    let max_x = (best[2] - w).max(best[0]);
    let max_y = (best[3] - h).max(best[1]);
    [
        x0.clamp(best[0], max_x) as i32,
        y0.clamp(best[1], max_y) as i32,
    ]
}

fn fully_covered(target: [i64; 4], monitors: &[[i64; 4]]) -> bool {
    let mut rem = vec![target];
    for &mon in monitors {
        let mut next = Vec::new();
        for r in rem {
            let (ix0, iy0) = (r[0].max(mon[0]), r[1].max(mon[1]));
            let (ix1, iy1) = (r[2].min(mon[2]), r[3].min(mon[3]));
            if ix0 >= ix1 || iy0 >= iy1 {
                next.push(r);
                continue;
            }
            if r[1] < iy0 {
                next.push([r[0], r[1], r[2], iy0]);
            }
            if iy1 < r[3] {
                next.push([r[0], iy1, r[2], r[3]]);
            }
            if r[0] < ix0 {
                next.push([r[0], iy0, ix0, iy1]);
            }
            if ix1 < r[2] {
                next.push([ix1, iy0, r[2], iy1]);
            }
        }
        rem = next;
        if rem.is_empty() {
            return true;
        }
    }
    rem.is_empty()
}

fn overlap_area(a: [i64; 4], b: [i64; 4]) -> i128 {
    let dx = (a[2].min(b[2]) - a[0].max(b[0])).max(0) as i128;
    let dy = (a[3].min(b[3]) - a[1].max(b[1])).max(0) as i128;
    dx * dy
}

fn distance_sq(a: [i64; 4], b: [i64; 4]) -> i128 {
    let gap = |axis: usize| (b[axis] - a[axis + 2]).max(a[axis] - b[axis + 2]).max(0);
    let (dx, dy) = (i128::from(gap(0)), i128::from(gap(1)));
    dx * dx + dy * dy
}

/// Recycle restoration always targets one work area. Reduce the margin before
/// sacrificing pixels on a nearly-full display; anchor oversized axes at the start.
pub(in crate::desktop) fn recycle_origin(
    origin: [i32; 2],
    size: (u32, u32),
    areas: &[([i32; 4], u32)],
    used: &[[i32; 2]],
) -> [i32; 2] {
    let [x, y] = origin.map(i64::from);
    let (w, h) = (i64::from(size.0), i64::from(size.1));
    let target = [x, y, x + w, y + h];
    let &(area, dpi) = areas
        .iter()
        .max_by_key(|(r, _)| {
            let bounds = r.map(i64::from);
            (overlap_area(target, bounds), -distance_sq(target, bounds))
        })
        .expect("work area snapshot must not be empty");
    let [left, top, right, bottom] = area.map(i64::from);
    let dip = |v: i64| ((v * i64::from(dpi) + 48) / 96).max(1);
    let fit = |p: i64, start: i64, end: i64, extent: i64| {
        let room = end - start - extent;
        if room < 0 {
            return (start + dip(8).min(end - start - 1)) as i32;
        }
        let margin = dip(8).min(room / 2);
        p.clamp(start + margin, end - extent - margin) as i32
    };
    let clamp = |x, y| [fit(x, left, right, w), fit(y, top, bottom, h)];
    let first = clamp(x, y);
    if !used.contains(&first) {
        return first;
    }
    let [x, y] = first.map(i64::from);
    for i in 1..=used.len() {
        let step = i as i64 * dip(20);
        for (dx, dy) in [
            (step, step),
            (-step, -step),
            (step, 0),
            (-step, 0),
            (0, step),
            (0, -step),
        ] {
            let point = clamp(x + dx, y + dy);
            if !used.contains(&point) {
                return point;
            }
        }
    }
    first
}

pub(in crate::desktop) struct Batch {
    profile_root: Option<PathBuf>,
    center: POINT,
    monitors: Vec<[i32; 4]>,
    items: Vec<RestoreEntry>,
}

struct RestoreEntry {
    key: Arc<()>,
    size: (u32, u32),
    digest: Option<String>,
    pending: Option<crate::pixels::Pixels>,
    vector_digest: Option<String>,
    pending_vectors: Option<crate::pixels::Pixels>,
    origin: Option<[i32; 2]>,
    fallback: Image,
}

pub(super) unsafe fn snapshot(
    source_hwnd: HWND,
    view: &View,
    items: Vec<(Arc<()>, Image)>,
) -> Result<Batch> {
    let mut client = RECT::default();
    GetClientRect(source_hwnd, &mut client)?;
    let mut center = POINT {
        x: client.right / 2,
        y: client.bottom / 2,
    };
    ClientToScreen(source_hwnd, &mut center).ok()?;
    let monitors = crate::desktop::capture_monitors::work_areas()?
        .into_iter()
        .map(|(area, _)| area)
        .collect();
    let unavailable = || {
        Error::new(
            E_FAIL,
            crate::ui_text::text("app-history-preview-unavailable"),
        )
    };
    if !(1..=MAX_BATCH).contains(&items.len()) {
        return Err(unavailable());
    }
    // The current history may have changed since the gesture. Reject the
    // entire request rather than pinning only the entries still present.
    let mut entries = Vec::with_capacity(items.len());
    for (key, fallback) in items {
        let shot = view.data.by_key(&key).ok_or_else(unavailable)?;
        entries.push(RestoreEntry {
            key,
            size: (shot.width, shot.height),
            digest: shot.original_digest.clone(),
            pending: shot.pending_original.clone(),
            vector_digest: shot.vector_digest.clone(),
            pending_vectors: shot.pending_vectors.clone(),
            origin: shot.capture_origin(),
            fallback,
        });
    }
    let items = entries;
    Ok(Batch {
        profile_root: view.profile_root.clone(),
        center,
        monitors,
        items,
    })
}

pub(super) fn placement(
    raw: [i32; 2],
    size: (u32, u32),
    monitors: &[[i32; 4]],
    used: &[[i32; 2]],
) -> [i32; 2] {
    let first = clamp_origin_to_monitors(raw, size, monitors);
    if !used.contains(&first) {
        return first;
    }
    // Search from the clamped point, not the potentially distant saved origin.
    // Oversized pins with no alternative position may overlap rather than lose pixels.
    for step in (1..=MAX_BATCH as i32).map(|i| i * 24) {
        for (dx, dy) in [
            (step, step),
            (-step, -step),
            (step, 0),
            (-step, 0),
            (0, step),
            (0, -step),
        ] {
            let candidate = clamp_origin_to_monitors(
                [first[0].saturating_add(dx), first[1].saturating_add(dy)],
                size,
                monitors,
            );
            if !used.contains(&candidate) {
                return candidate;
            }
        }
    }
    first
}

impl Batch {
    pub(in crate::desktop) fn prepare(
        self,
        cancel: &AtomicBool,
    ) -> std::result::Result<Option<Vec<PreparedDocument>>, String> {
        let stopped = crate::blur::cancel_check(cancel);
        let mut prepared = Vec::with_capacity(self.items.len());
        let mut used = Vec::with_capacity(self.items.len());
        for item in self.items {
            if stopped() {
                return Ok(None);
            }
            let original = crate::capture_history::originals::raw_png(
                self.profile_root.as_deref(),
                item.digest.as_deref(),
                item.pending.as_ref(),
            )
            .and_then(|png| crate::capture_history::originals::decode_png(&png).ok())
            .filter(|image| (image.width, image.height) == item.size);
            // Never silently reopen an unredacted thumbnail when a vector layer was expected.
            let unavailable = || crate::ui_text::text("app-history-preview-unavailable").to_owned();
            let verified = original.is_some();
            if !verified && item.vector_digest.is_some() {
                return Err(unavailable());
            }
            let image = original.unwrap_or(item.fallback);
            let mut pin = PreparedDocument::from_image_with_cancel(image, true, stopped)
                .map_err(|e| e.to_string())?;
            pin.history_key = verified.then_some(item.key);
            if item.vector_digest.is_some() {
                let bytes = crate::capture_history::vectors::read(
                    self.profile_root.as_deref(),
                    item.vector_digest.as_deref(),
                    item.pending_vectors.as_ref(),
                )
                .ok_or_else(unavailable)?;
                match crate::capture_history::vectors::restore_editor(&bytes, &pin.image, cancel) {
                    Ok(editor) => {
                        pin.history_text =
                            crate::desktop::translation_overrides::Table::from_history(
                                &bytes,
                                [pin.image.width, pin.image.height],
                            )
                            .map_err(|_| unavailable())?;
                        pin.editable = Some(crate::desktop::clipboard_editable::Prepared {
                            fresh_text: false,
                            editor,
                            opacity: 1.0,
                            frame_style: Default::default(),
                        });
                    }
                    Err(_) if stopped() => return Ok(None),
                    Err(_) => return Err(unavailable()),
                }
            }
            let raw = item.origin.unwrap_or([
                self.center.x.saturating_sub(pin.image.width as i32 / 2),
                self.center.y.saturating_sub(pin.image.height as i32 / 2),
            ]);
            let [x, y] = placement(
                raw,
                (pin.image.width, pin.image.height),
                &self.monitors,
                &used,
            );
            pin.capture_origin = Some(POINT { x, y });
            used.push([x, y]);
            prepared.push(pin);
        }
        Ok((!stopped()).then_some(prepared))
    }
}
