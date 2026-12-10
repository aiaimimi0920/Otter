//! Physical work-area docking and hit rectangles share exactly the paint geometry.
use crate::capture_loupe_layout::{scale, Bounds};

const HEIGHT: i32 = 76;
const SWATCH: i32 = 110;
const ACTIONS: i32 = 112;
const PAD: i32 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Hit {
    Color(usize),
    CopyCss,
    PinCard,
    Close,
}

pub fn place_dock(pin: Bounds, work: Bounds, dpi: u32, count: usize) -> Bounds {
    let [l, t, r, b] = work;
    let gap = scale(8, dpi);
    let w = scale(PAD * 2 + count.min(6) as i32 * SWATCH + ACTIONS, dpi).min(r - l);
    let h = scale(HEIGHT, dpi).min(b - t);
    let center = i64::from(pin[0]) + i64::from(pin[2]);
    let x = ((center - i64::from(w)).div_euclid(2) as i32).clamp(l, r - w);
    let below = pin[3].saturating_add(gap);
    let y = if below <= b - h {
        below
    } else {
        pin[1].saturating_sub(gap + h)
    }
    .clamp(t, b - h);
    [x, y, x + w, y + h]
}

pub struct Dock {
    pub spectrum: Bounds,
    pub colors: [Bounds; 6],
    pub buttons: [Bounds; 3],
    count: usize,
}

impl Dock {
    pub fn new(width: i32, dpi: u32, count: usize) -> Self {
        let count = count.min(6);
        let total = PAD * 2 + count as i32 * SWATCH + ACTIONS;
        let x = |v| (i64::from(width) * i64::from(v) / i64::from(total)) as i32;
        let y = |v| scale(v, dpi);
        let rect = |l, t, r, b| [x(l), y(t), x(r), y(b)];
        let action = PAD + count as i32 * SWATCH;
        Self {
            spectrum: rect(PAD, 7, total - PAD, 11),
            colors: std::array::from_fn(|i| {
                let l = PAD + i as i32 * SWATCH;
                rect(l, 15, l + SWATCH - 4, 68)
            }),
            buttons: [
                rect(action, 15, action + 84, 40),
                rect(action, 43, action + 84, 68),
                rect(action + 88, 15, action + ACTIONS, 40),
            ],
            count,
        }
    }

    pub fn hit(&self, [x, y]: [i32; 2]) -> Option<Hit> {
        let inside = |[l, t, r, b]: Bounds| x >= l && x < r && y >= t && y < b;
        self.colors[..self.count]
            .iter()
            .copied()
            .position(inside)
            .map(Hit::Color)
            .or_else(|| {
                self.buttons
                    .iter()
                    .copied()
                    .position(inside)
                    .map(|i| [Hit::CopyCss, Hit::PinCard, Hit::Close][i])
            })
    }
}

pub fn spectral_segments(
    bounds: Bounds,
    shares: impl IntoIterator<Item = u16>,
) -> impl Iterator<Item = Bounds> {
    let [l, t, r, b] = bounds;
    let mut offset = 0i64;
    let x = move |p| l + (i64::from(r - l) * p / 1000) as i32;
    shares.into_iter().map(move |share| {
        let left = x(offset);
        offset += i64::from(share);
        [left, t, x(offset), b]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_palette_layout_docks_below_and_flips_above_at_negative_work_area_bottom() {
        let work = [-1920, -900, 0, 0];
        let space = [-1160, -800, -760, -500];
        let bottom = [-1160, -400, -760, -30];
        for dpi in [96, 144, 192] {
            let [l, t, r, b] = place_dock(space, work, dpi, 6);
            assert_eq!(t, space[3] + scale(8, dpi));
            assert_eq!(b - t, scale(HEIGHT, dpi));
            assert!((l + r).abs_diff(space[0] + space[2]) <= 1);
            assert_eq!(place_dock([-180, -800, 0, -500], work, dpi, 6)[2], 0);
            assert_eq!(
                place_dock(bottom, work, dpi, 6)[3],
                bottom[1] - scale(8, dpi)
            );
        }
    }

    #[test]
    fn pin_palette_layout_regions_do_not_accept_gaps_and_spectrum_covers_width() {
        let dock = Dock::new(388, 144, 3);
        let center = |[l, t, r, b]: Bounds| [(l + r) / 2, (t + b) / 2];
        for i in 0..3 {
            assert_eq!(dock.hit(center(dock.colors[i])), Some(Hit::Color(i)));
        }
        for (bounds, hit) in dock
            .buttons
            .into_iter()
            .zip([Hit::CopyCss, Hit::PinCard, Hit::Close])
        {
            assert_eq!(dock.hit(center(bounds)), Some(hit));
        }
        assert_eq!(dock.hit(center(dock.spectrum)), None);
        let pieces: Vec<_> = spectral_segments(dock.spectrum, [333, 334, 333]).collect();
        assert_eq!(pieces[0][0], dock.spectrum[0]);
        assert_eq!(pieces[2][2], dock.spectrum[2]);
        assert_eq!(pieces[0][2], pieces[1][0]);
    }
}
