//! DPI-adaptive recording frame geometry: 4-edge pan, 8-handle resize,
//! and aspect/resolution presets clamped within multi-monitor bounds.

pub const MIN_SIDE: i32 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Bounds {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }
    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramePreset {
    Free,
    FullHd1080,
    Hd720,
    Ratio16x9,
    Ratio1x1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitZone {
    Handle(u8),
    Move,
}

pub fn outer_bounds(r: Bounds, pad: i32) -> Bounds {
    let p = pad.max(1);
    Bounds {
        left: r.left - p,
        top: r.top - p,
        right: r.right + p,
        bottom: r.bottom + p,
    }
}

pub fn handle_rects(w: i32, h: i32, pad: i32, hs: i32) -> [Bounds; 8] {
    let l = pad - hs;
    let r = w - pad;
    let t = pad - hs;
    let b = h - pad;
    let mx = w / 2 - hs / 2;
    let my = h / 2 - hs / 2;
    let mk = |x: i32, y: i32| Bounds {
        left: x,
        top: y,
        right: x + hs,
        bottom: y + hs,
    };
    [
        mk(l, t),
        mk(mx, t),
        mk(r, t),
        mk(r, my),
        mk(r, b),
        mk(mx, b),
        mk(l, b),
        mk(l, my),
    ]
}

pub fn hit_test(
    w: i32,
    h: i32,
    pad: i32,
    hs: i32,
    border_hot: i32,
    x: i32,
    y: i32,
) -> Option<HitZone> {
    let slop = (hs / 4).max(3);
    if let Some(idx) = handle_rects(w, h, pad, hs)
        .into_iter()
        .enumerate()
        .find_map(|(i, r)| {
            (x >= r.left - slop && x <= r.right + slop && y >= r.top - slop && y <= r.bottom + slop)
                .then_some(i as u8)
        })
    {
        return Some(HitZone::Handle(idx));
    }
    let hot = border_hot.max(4);
    let in_outer = x >= pad - hot && x <= w - pad + hot && y >= pad - hot && y <= h - pad + hot;
    let in_inner = x > pad + hot && x < w - pad - hot && y > pad + hot && y < h - pad - hot;
    (in_outer && !in_inner).then_some(HitZone::Move)
}

pub fn apply_resize(start: Bounds, mon: Bounds, idx: u8, dx: i32, dy: i32) -> Bounds {
    let edge = |old: i32, delta: i32, min, max| {
        if min <= max {
            old.saturating_add(delta).clamp(min, max)
        } else {
            old
        }
    };
    let mut r = start;
    if matches!(idx, 0 | 6 | 7) {
        r.left = edge(start.left, dx, mon.left, r.right.saturating_sub(MIN_SIDE));
    }
    if matches!(idx, 2 | 3 | 4) {
        r.right = edge(start.right, dx, r.left.saturating_add(MIN_SIDE), mon.right);
    }
    if matches!(idx, 0 | 1 | 2) {
        r.top = edge(start.top, dy, mon.top, r.bottom.saturating_sub(MIN_SIDE));
    }
    if matches!(idx, 4 | 5 | 6) {
        r.bottom = edge(start.bottom, dy, r.top.saturating_add(MIN_SIDE), mon.bottom);
    }
    r
}

pub fn apply_resize_with_preset(
    start: Bounds,
    mon: Bounds,
    idx: u8,
    dx: i32,
    dy: i32,
    preset: FramePreset,
) -> Bounds {
    let (num, den) = match preset {
        FramePreset::Ratio16x9 => (16, 9),
        FramePreset::Ratio1x1 => (1, 1),
        _ => return apply_resize(start, mon, idx, dx, dy),
    };
    let raw = apply_resize(start, mon, idx, dx, dy);
    let (uw, uh) = (2 * num, 2 * den);
    let avail_w = if matches!(idx, 0 | 6 | 7) {
        start.right - mon.left
    } else if matches!(idx, 2 | 3 | 4) {
        mon.right - start.left
    } else {
        mon.width()
    };
    let avail_h = if matches!(idx, 0 | 1 | 2) {
        start.bottom - mon.top
    } else if matches!(idx, 4 | 5 | 6) {
        mon.bottom - start.top
    } else {
        mon.height()
    };
    let min_u = ((MIN_SIDE + uw - 1) / uw)
        .max((MIN_SIDE + uh - 1) / uh)
        .max(1);
    let max_u = (avail_w / uw).min(avail_h / uh);
    if max_u < min_u {
        return apply_preset(raw, mon, preset);
    }
    let want_u = match idx {
        1 | 5 => (raw.height() + uh / 2) / uh,
        3 | 7 => (raw.width() + uw / 2) / uw,
        _ if i64::from(dx.abs()) * i64::from(den) >= i64::from(dy.abs()) * i64::from(num) => {
            (raw.width() + uw / 2) / uw
        }
        _ => (raw.height() + uh / 2) / uh,
    }
    .clamp(min_u, max_u);
    let (tw, th) = (want_u * uw, want_u * uh);
    let left = if matches!(idx, 0 | 6 | 7) {
        start.right - tw
    } else if matches!(idx, 2 | 3 | 4) {
        start.left
    } else {
        ((start.left + start.right - tw) / 2).clamp(mon.left, (mon.right - tw).max(mon.left))
    };
    let top = if matches!(idx, 0 | 1 | 2) {
        start.bottom - th
    } else if matches!(idx, 4 | 5 | 6) {
        start.top
    } else {
        ((start.top + start.bottom - th) / 2).clamp(mon.top, (mon.bottom - th).max(mon.top))
    };
    Bounds {
        left,
        top,
        right: left + tw,
        bottom: top + th,
    }
}

pub fn apply_pan(start: Bounds, mon: Bounds, dx: i32, dy: i32) -> Bounds {
    let w = start.width().max(1);
    let h = start.height().max(1);
    let max_x = (mon.right - w).max(mon.left);
    let max_y = (mon.bottom - h).max(mon.top);
    let left = start.left.saturating_add(dx).clamp(mon.left, max_x);
    let top = start.top.saturating_add(dy).clamp(mon.top, max_y);
    Bounds {
        left,
        top,
        right: (left + w).min(mon.right),
        bottom: (top + h).min(mon.bottom),
    }
}

pub fn apply_preset(current: Bounds, mon: Bounds, preset: FramePreset) -> Bounds {
    let mw = mon.width().max(MIN_SIDE);
    let mh = mon.height().max(MIN_SIDE);
    let (tw, th) = match preset {
        FramePreset::Free => return apply_pan(current, mon, 0, 0),
        FramePreset::FullHd1080 => fit_aspect(1920, 1080, mw, mh, true),
        FramePreset::Hd720 => fit_aspect(1280, 720, mw, mh, true),
        FramePreset::Ratio16x9 => fit_ratio(
            current.width().max(MIN_SIDE),
            current.height().max(MIN_SIDE),
            16,
            9,
            mw,
            mh,
        ),
        FramePreset::Ratio1x1 => fit_ratio(
            current.width().max(MIN_SIDE),
            current.height().max(MIN_SIDE),
            1,
            1,
            mw,
            mh,
        ),
    };
    let cx = (current.left + current.right) / 2;
    let cy = (current.top + current.bottom) / 2;
    let left = (cx - tw / 2).clamp(mon.left, (mon.right - tw).max(mon.left));
    let top = (cy - th / 2).clamp(mon.top, (mon.bottom - th).max(mon.top));
    Bounds {
        left,
        top,
        right: (left + tw).min(mon.right),
        bottom: (top + th).min(mon.bottom),
    }
}

fn fit_aspect(rw: i32, rh: i32, mw: i32, mh: i32, cap_to_target: bool) -> (i32, i32) {
    let max_w = if cap_to_target { mw.min(rw) } else { mw };
    let max_h = if cap_to_target { mh.min(rh) } else { mh };
    let (mut w, mut h) = if i64::from(max_w) * i64::from(rh) <= i64::from(max_h) * i64::from(rw) {
        (
            max_w,
            ((i64::from(max_w) * i64::from(rh)) / i64::from(rw)) as i32,
        )
    } else {
        (
            ((i64::from(max_h) * i64::from(rw)) / i64::from(rh)) as i32,
            max_h,
        )
    };
    w = (w & !1).max(MIN_SIDE.min(mw));
    h = (h & !1).max(MIN_SIDE.min(mh));
    (w, h)
}

fn fit_ratio(cur_w: i32, cur_h: i32, num: i32, den: i32, mw: i32, mh: i32) -> (i32, i32) {
    // Each unit is an even exact-aspect frame; round the requested size up,
    // then constrain it to the whole units the monitor can actually contain.
    let (unit_w, unit_h) = (2 * num, 2 * den);
    let units = (mw / unit_w).min(mh / unit_h);
    if units <= 0 {
        return fit_aspect(num, den, mw, mh, false);
    }
    let ceil = |value: i32, unit| 1 + (value.max(1) - 1) / unit;
    let count = ceil(cur_w, unit_w).max(ceil(cur_h, unit_h)).min(units);
    (count * unit_w, count * unit_h)
}

#[cfg(test)]
#[path = "record_frame_presets_tests.rs"]
mod tests;
