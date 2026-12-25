//! A zoomed preview samples only the visible screen rectangle. Its translation
//! is also used by the host for the blue crop, orange viewport and hit region.
use super::super::PanoramicMinimap;
use crate::pixels::Pixels;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewZoom {
    pub percent: u32,
    pub stage: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoomWindow {
    pub scaled: [u32; 2],
    pub offset: [u32; 2],
    pub size: [u32; 2],
}

#[derive(Clone, Debug)]
pub struct PreviewDetail {
    pub window: ZoomWindow,
    pub pixels: Pixels,
}

impl ZoomWindow {
    pub(in crate::long_capture) fn whole(w: u32, h: u32) -> Self {
        Self {
            scaled: [w, h],
            offset: [0, 0],
            size: [w, h],
        }
    }
    pub(super) fn source_span(self, i: usize, n: u32) -> (i64, u32) {
        let edge = |v| {
            (i64::from(v) * i64::from(n) + i64::from(self.scaled[i]) / 2)
                / i64::from(self.scaled[i])
        };
        let start = edge(self.offset[i]);
        (start, (edge(self.offset[i] + self.size[i]) - start) as u32)
    }
}

impl PreviewZoom {
    pub fn window(self, map: &PanoramicMinimap) -> ZoomWindow {
        let (x, y, w, h) = map.active_viewport;
        let (ew, eh) = map.envelope_size;
        let scale =
            |n| ((u64::from(n) * u64::from(self.percent.clamp(1, 100)) + 50) / 100).max(1) as u32;
        let mut view = ZoomWindow::whole(scale(ew), scale(eh));
        for (i, (at, extent, full)) in [(x - map.image.x, w, ew), (y - map.image.y, h, eh)]
            .into_iter()
            .enumerate()
        {
            let size = view.scaled[i].min(self.stage[i].clamp(1, 8192));
            view.size[i] = size;
            // Follow the active frame proportionally rather than centering
            // it on every step: return travel remains visible at both ends.
            let travel = i64::from(full.saturating_sub(extent));
            let overflow = i64::from(view.scaled[i] - size);
            view.offset[i] = if travel == 0 || scale(extent) > size {
                ((at * 2 + i64::from(extent)) * i64::from(view.scaled[i])
                    / (2 * i64::from(full.max(1)))
                    - i64::from(size) / 2)
                    .clamp(0, overflow) as u32
            } else {
                ((at.clamp(0, travel) * overflow + travel / 2) / travel) as u32
            };
        }
        view
    }
}
