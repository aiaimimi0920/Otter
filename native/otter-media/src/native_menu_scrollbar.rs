//! Menus scroll by whole rows; drawing, track hits, and absolute dragging share client-pixel geometry.
use windows::Win32::Foundation::RECT;
#[derive(Clone, Copy)]
pub struct Bar {
    pub track: RECT,
    pub thumb: RECT,
    max: usize,
    travel: i32,
}
impl Bar {
    pub fn new(
        width: i32,
        height: i32,
        row: i32,
        total: usize,
        visible: usize,
        first: usize,
    ) -> Option<Self> {
        if width <= 0
            || height <= 0
            || row <= 0
            || visible == 0
            || total <= visible
            || total > super::MAX_GALLERY_ITEMS
        {
            return None;
        }
        let max = total - visible;
        let length = ((i64::from(height) * visible as i64 / total as i64) as i32)
            .max((row / 2).max(1))
            .min(height);
        let travel = height - length;
        let top = (i64::from(travel) * first.min(max) as i64 / max as i64) as i32;
        let track = RECT {
            left: width - (row / 3).clamp(6, 24).min(width),
            top: 0,
            right: width,
            bottom: height,
        };
        Some(Self {
            track,
            thumb: RECT {
                top,
                bottom: top + length,
                ..track
            },
            max,
            travel,
        })
    }
    pub fn hit(&self, x: i32, y: i32) -> bool {
        x >= self.track.left && x < self.track.right && y >= 0 && y < self.track.bottom
    }
    pub fn in_thumb(&self, y: i32) -> bool {
        y >= self.thumb.top && y < self.thumb.bottom
    }
    pub fn drag(&self, start_y: i32, first: usize, y: i32) -> usize {
        if self.travel <= 0 {
            return first.min(self.max);
        }
        (first as i64
            + (i64::from(y) - i64::from(start_y)) * self.max as i64 / i64::from(self.travel))
        .clamp(0, self.max as i64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_is_bounded_for_tiny_viewports_and_extreme_drag() {
        for width in [1, 10, 320] {
            for height in [1, 10, 300] {
                let bar = Bar::new(width, height, 28, 40, 12, 0).unwrap();
                assert!(bar.thumb.top >= 0 && bar.thumb.bottom <= height && bar.track.left >= 0);
                // With no thumb travel, preserve the starting row rather than jump.
                let (forward, backward) = if height <= 14 { (6, 22) } else { (28, 0) };
                assert_eq!(bar.drag(i32::MIN, 6, i32::MAX), forward);
                assert_eq!(bar.drag(i32::MAX, 22, i32::MIN), backward);
            }
        }
        assert!(Bar::new(320, 300, 28, 2, 12, 0).is_none());
    }

    #[test]
    fn scroll_track_and_thumb_have_exclusive_edges_and_share_gallery_budget() {
        let bar = Bar::new(320, 300, 28, 4096, 12, usize::MAX).unwrap();
        assert_eq!(
            (bar.track.left, bar.thumb.top, bar.thumb.bottom),
            (311, 286, 300)
        );
        assert!(!bar.hit(310, 0));
        assert!(bar.hit(311, 0));
        assert!(!bar.hit(320, 0));
        assert!(!bar.hit(311, 300));
        assert!(!bar.in_thumb(285));
        assert!(bar.in_thumb(286));
        assert!(!bar.in_thumb(300));
        assert!(Bar::new(320, 300, 28, 4097, 12, 0).is_none());
    }
}
