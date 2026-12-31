//! Preferences interaction policy. The host owns monitor queries, HWNDs, timers and painting.

pub const WIN_W: i32 = 860;
pub const WIN_H: i32 = 580;

pub fn px(dpi: u32, dip: i32) -> i32 {
    let d = dpi.max(48) as i32;
    (dip * d + 48) / 96
}

/// Preserve the exact configured value without changing the order of the presets.
/// Return the selection with the list so callers never fall back to an unrelated row.
pub fn with_current<T: Copy + Eq>(presets: &[T], current: T) -> (Vec<T>, usize) {
    if let Some(index) = presets.iter().position(|&value| value == current) {
        return (presets.to_vec(), index);
    }
    let mut values = Vec::with_capacity(presets.len() + 1);
    values.extend_from_slice(presets);
    values.push(current);
    (values, presets.len())
}

/// Accumulate precision-wheel deltas toward one bounded target, never a queue.
#[derive(Default)]
pub struct Wheel {
    target: Option<i32>,
    remainder: i64,
}

impl Wheel {
    pub fn running(&self) -> bool {
        self.target.is_some()
    }

    /// Timer allocation failed: jump to the final position, preserving subpixel input.
    pub fn finish(&mut self) -> Option<i32> {
        self.target.take()
    }

    pub fn feed(&mut self, pos: i32, delta: i32, dpi: u32, max: i32) {
        let distance = self.remainder - i64::from(delta) * i64::from(px(dpi, 38));
        let base = i64::from(self.target.unwrap_or(pos));
        let units = (base * 120 + distance).clamp(0, i64::from(max) * 120);
        let next = base + (units - base * 120) / 120;
        self.remainder = units - next * 120;
        self.target = (next != i64::from(pos)).then_some(next as i32);
    }

    pub fn step(&mut self, pos: i32) -> Option<i32> {
        let end = self.target?;
        let next = end - (end - pos) / 2;
        if next == end {
            self.target = None;
        }
        Some(next)
    }
}

/// Only Win32 value types cross this boundary; no monitor or window handles.
#[cfg(windows)]
pub mod placement {
    use windows::Win32::Foundation::{POINT, RECT};

    pub fn place_near_anchor(anchor: POINT, work: RECT, w: i32, h: i32, margin: i32) -> (i32, i32) {
        let min_x = work.left + margin;
        let max_x = (work.right - w - margin).max(min_x);
        let min_y = work.top + margin;
        let max_y = (work.bottom - h - margin).max(min_y);
        let mid_x = (work.left + work.right) / 2;
        let mid_y = (work.top + work.bottom) / 2;
        let raw_x = if anchor.x >= mid_x {
            anchor.x - w + 24
        } else {
            anchor.x - 24
        };
        let raw_y = if anchor.y >= mid_y {
            anchor.y - h - margin
        } else {
            anchor.y + margin
        };
        (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
    }

    // Fit the fixed DIP layout to the actual target monitor, not a hidden tray owner.
    pub fn fit_dpi(dpi: u32, work: RECT, width: i32, height: i32) -> u32 {
        let fit = |size: i32, dip: i32| (size.max(0) as u64 * 96 / (dip + 24) as u64) as u32;
        dpi.min(fit(work.right - work.left, width))
            .min(fit(work.bottom - work.top, height))
            .max(48)
    }

    #[test]
    fn preferences_scale_fits_short_work_area_and_keeps_full_dpi_when_possible() {
        use super::{px, WIN_H, WIN_W};
        for requested in [96, 120, 144, 192] {
            for (width, height) in [(1920, 1040), (3840, 2120), (1280, 680), (800, 480)] {
                let work = RECT {
                    left: -width,
                    top: 0,
                    right: 0,
                    bottom: height,
                };
                let dpi = fit_dpi(requested, work, WIN_W, WIN_H);
                assert!(px(dpi, WIN_W) <= width && px(dpi, WIN_H) <= height);
                if width == 3840 {
                    assert_eq!(dpi, requested);
                }
            }
        }
    }

    #[test]
    fn preferences_anchor_places_dialog_near_tray_inside_work_area() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let (w, h, m) = (860, 580, 12);
        let (x, y) = place_near_anchor(POINT { x: 1840, y: 1030 }, work, w, h, m);
        assert!(x >= work.left + m && x + w <= work.right - m);
        assert!(y >= work.top + m && y + h <= work.bottom - m);
        assert!(x > 900 && y > 350, "unexpected tray position: ({x}, {y})");
        let (tx, ty) = place_near_anchor(POINT { x: 40, y: 20 }, work, w, h, m);
        assert_eq!((tx, ty), (16, 20 + m));
        let (cx, cy) = place_near_anchor(POINT { x: 5, y: 5 }, work, w, h, m);
        assert_eq!((cx, cy), (work.left + m, 5 + m));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(wheel: &mut Wheel, mut pos: i32) -> i32 {
        for _ in 0..32 {
            let Some(next) = wheel.step(pos) else {
                return pos;
            };
            assert_ne!(next, pos);
            pos = next;
        }
        panic!("wheel must settle without a perpetual timer");
    }

    #[test]
    fn wheel_accumulates_precision_deltas_and_reverses_before_settling() {
        for dpi in [96, 120, 144, 192] {
            let mut wheel = Wheel::default();
            for _ in 0..120 {
                wheel.feed(0, -1, dpi, 500);
            }
            let first = wheel.step(0).unwrap();
            assert!((1..px(dpi, 38)).contains(&first));
            assert_eq!(settle(&mut wheel, first), px(dpi, 38));
            wheel.feed(0, -240, dpi, 500);
            let pos = wheel.step(0).unwrap();
            wheel.feed(pos, 120, dpi, 500);
            assert_eq!(settle(&mut wheel, pos), px(dpi, 38));
            wheel.feed(0, i16::MIN.into(), dpi, 49);
            assert_eq!(settle(&mut wheel, 0), 49);
            wheel.feed(49, i16::MAX.into(), dpi, 49);
            assert_eq!(settle(&mut wheel, 49), 0);
            assert_eq!(wheel.remainder, 0);
        }
    }

    #[test]
    fn preferences_cache_megabytes_round_trip_every_byte_without_rounding() {
        let presets = [256 * 1024 * 1024, 0];
        for bytes in [
            0u64,
            1,
            1_048_575,
            1_048_576,
            1_048_577,
            33_554_433,
            256_000_000,
            presets[0] - 1,
            presets[0],
            presets[0] + 1,
            17_179_869_184,
        ] {
            let (values, selected) = with_current(&presets, bytes);
            assert_eq!(&values[..presets.len()], &presets, "reordered for {bytes}");
            assert_eq!(
                values.len(),
                presets.len() + usize::from(!presets.contains(&bytes))
            );
            assert_eq!(values[selected], bytes);
            assert_eq!(values.iter().filter(|&&v| v == bytes).count(), 1);
        }
    }
}
