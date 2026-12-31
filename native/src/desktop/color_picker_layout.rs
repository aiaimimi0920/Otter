//! Modern-inspector (Scheme C) logical DIP geometry, pointer-anchored placement, and Z-order topmost detection.
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetParent, GetWindow, GetWindowDisplayAffinity, GetWindowLongPtrW, GA_ROOTOWNER,
    GWL_EXSTYLE, GW_OWNER, WS_EX_TOPMOST,
};

pub(super) const WIDTH: i32 = 248;
pub(super) const BODY_HEIGHT: i32 = 278;
pub(super) const TIP_HEIGHT: i32 = 6;
pub(super) const TOTAL_HEIGHT: i32 = BODY_HEIGHT + TIP_HEIGHT;
pub(super) const COLUMNS: usize = 8;
const ROW_STEP: i32 = 25;
const COLUMN_STEP: i32 = 29;

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub dpi: u32,
    pub allow_alpha: bool,
    pub screen_pick: bool,
    pub above: bool,
    pub pointer_x: i32,
    pub screen: RECT,
}

pub(super) fn px(v: i32, dpi: u32) -> i32 {
    (v * dpi.max(96) as i32 + 48) / 96
}

pub(super) fn dip(v: i32, dpi: u32) -> i32 {
    ((v as f32) * 96.0 / (dpi.max(96) as f32)).floor() as i32
}

pub(super) fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

pub(super) fn inside(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

impl Layout {
    pub fn anchored(
        anchor: RECT,
        work: RECT,
        dpi: u32,
        allow_alpha: bool,
        screen_pick: bool,
    ) -> Self {
        let w = px(WIDTH, dpi).min((work.right - work.left - px(16, dpi)).max(1));
        let h = px(TOTAL_HEIGHT, dpi).min((work.bottom - work.top - px(16, dpi)).max(1));
        let left = (anchor.left - px(6, dpi)).clamp(
            work.left + px(8, dpi),
            (work.right - w - px(8, dpi)).max(work.left + px(8, dpi)),
        );
        let below = anchor.bottom + px(4, dpi);
        let (above, top) = if below + h <= work.bottom - px(8, dpi) {
            (false, below)
        } else if anchor.top - px(4, dpi) - h >= work.top + px(8, dpi) {
            (true, anchor.top - px(4, dpi) - h)
        } else {
            (
                false,
                below.clamp(
                    work.top + px(8, dpi),
                    (work.bottom - h - px(8, dpi)).max(work.top + px(8, dpi)),
                ),
            )
        };
        let center_x = (anchor.left + anchor.right) / 2;
        let pointer_x = (center_x - left).clamp(px(16, dpi), (w - px(16, dpi)).max(px(16, dpi)));
        Self {
            dpi,
            allow_alpha,
            screen_pick,
            above,
            pointer_x,
            screen: RECT {
                left,
                top,
                right: left + w,
                bottom: top + h,
            },
        }
    }

    pub fn body_top(self) -> i32 {
        if self.above {
            0
        } else {
            TIP_HEIGHT
        }
    }

    pub fn sv(self) -> RECT {
        rect(10, self.body_top() + 10, 228, 96)
    }

    pub fn pick_btn(self) -> Option<RECT> {
        self.screen_pick
            .then(|| rect(10, self.body_top() + 114, 28, 28))
    }

    pub fn preview_btn(self) -> RECT {
        if self.screen_pick {
            rect(44, self.body_top() + 114, 28, 28)
        } else {
            rect(10, self.body_top() + 114, 36, 28)
        }
    }

    pub fn hue_bar(self) -> RECT {
        let left = if self.screen_pick { 80 } else { 54 };
        let y = if self.allow_alpha { 116 } else { 123 };
        let h = if self.allow_alpha { 9 } else { 10 };
        rect(left, self.body_top() + y, 238 - left, h)
    }

    pub fn alpha_bar(self) -> Option<RECT> {
        let left = if self.screen_pick { 80 } else { 54 };
        self.allow_alpha
            .then(|| rect(left, self.body_top() + 131, 238 - left, 9))
    }

    /// Hit the whole thumb at either endpoint. The two 15-DIP bands touch
    /// at a half-open boundary; neither can steal a press from the other.
    pub fn drag_at(self, p: POINT) -> Option<u8> {
        let rail = |r: RECT| {
            inside(
                rect(
                    r.left - 6,
                    r.top - 3,
                    r.right - r.left + 12,
                    r.bottom - r.top + 6,
                ),
                p,
            )
        };
        if inside(self.sv(), p) {
            Some(0)
        } else if rail(self.hue_bar()) {
            Some(1)
        } else if self.alpha_bar().is_some_and(rail) {
            Some(2)
        } else {
            None
        }
    }

    pub fn mode_btn(self) -> RECT {
        rect(10, self.body_top() + 150, 48, 26)
    }

    pub fn hex_frame(self) -> RECT {
        let right = if self.allow_alpha { 184 } else { 238 };
        rect(62, self.body_top() + 150, right - 62, 26)
    }

    pub fn rgb_frames(self) -> [RECT; 3] {
        let right = if self.allow_alpha { 184 } else { 238 };
        let total = right - 62;
        let w = (total - 8) / 3;
        let y = self.body_top() + 150;
        [
            rect(62, y, w, 26),
            rect(62 + w + 4, y, w, 26),
            rect(62 + (w + 4) * 2, y, right - (62 + (w + 4) * 2), 26),
        ]
    }

    pub fn percent_frame(self) -> Option<RECT> {
        self.allow_alpha
            .then(|| rect(188, self.body_top() + 150, 50, 26))
    }

    pub fn palette_area(self) -> RECT {
        rect(10, self.body_top() + 191, 228, 48)
    }

    pub fn swatch(self, index: usize, scroll: i32) -> RECT {
        let col = (index % COLUMNS) as i32;
        let row = (index / COLUMNS) as i32;
        rect(
            self.palette_area().left + col * COLUMN_STEP,
            self.palette_area().top + 1 + row * ROW_STEP - scroll,
            22,
            21,
        )
    }

    pub fn swatch_remove(self, swatch: RECT) -> RECT {
        rect(swatch.right - 11, swatch.top + 1, 10, 10)
    }

    pub fn swatch_at(self, count: usize, scroll: i32, p: POINT) -> Option<(usize, bool)> {
        let area = self.palette_area();
        if !inside(area, p) {
            return None;
        }
        let col = (p.x - area.left) / COLUMN_STEP;
        let row = (p.y - area.top - 1 + scroll) / ROW_STEP;
        let index = row as usize * COLUMNS + col as usize;
        let cell = self.swatch(index, scroll);
        if index > count || !inside(cell, p) {
            return None;
        }
        // Match the round delete badge, not its bounding square (which would
        // take a normal click in the middle of a small color sample).
        let del = self.swatch_remove(cell);
        let dx = 2 * p.x + 1 - del.left - del.right;
        let dy = 2 * p.y + 1 - del.top - del.bottom;
        Some((index, dx * dx + dy * dy <= (del.right - del.left).pow(2)))
    }

    pub fn first_row(scroll: i32) -> usize {
        (scroll / ROW_STEP) as usize * COLUMNS
    }

    pub fn reveal(self, index: usize, scroll: i32) -> i32 {
        let area = self.palette_area();
        let cell = self.swatch(index, 0);
        scroll.clamp(cell.bottom + 1 - area.bottom, cell.top - 1 - area.top)
    }

    pub fn max_scroll(count: usize) -> i32 {
        // Include the trailing Add cell. Two complete rows already fit.
        let rows = (count + 1).div_ceil(COLUMNS) as i32;
        (rows - 2).max(0) * ROW_STEP
    }

    pub fn cancel_btn(self) -> RECT {
        rect(10, self.body_top() + 245, 111, 25)
    }

    pub fn apply_btn(self) -> RECT {
        rect(127, self.body_top() + 245, 111, 25)
    }

    pub fn to_px(self, r: RECT) -> RECT {
        RECT {
            left: px(r.left, self.dpi),
            top: px(r.top, self.dpi),
            right: px(r.right, self.dpi),
            bottom: px(r.bottom, self.dpi),
        }
    }
}

pub(super) unsafe fn chain_topmost(start: HWND) -> bool {
    let mut cur = start;
    for _ in 0..16 {
        if cur.is_invalid() {
            break;
        }
        if GetWindowLongPtrW(cur, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
            return true;
        }
        let next = GetWindow(cur, GW_OWNER)
            .ok()
            .filter(|h| !h.is_invalid())
            .or_else(|| GetParent(cur).ok().filter(|h| !h.is_invalid()));
        let Some(next) = next else { break };
        if next == cur {
            break;
        }
        cur = next;
    }
    let root = GetAncestor(start, GA_ROOTOWNER);
    !root.is_invalid() && GetWindowLongPtrW(root, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
}

pub(super) unsafe fn chain_affinity(start: HWND) -> u32 {
    let mut cur = start;
    for _ in 0..16 {
        if cur.is_invalid() {
            break;
        }
        let mut affinity = 0u32;
        if GetWindowDisplayAffinity(cur, &mut affinity).is_ok() && affinity != 0 {
            return affinity;
        }
        let next = GetWindow(cur, GW_OWNER)
            .ok()
            .filter(|h| !h.is_invalid())
            .or_else(|| GetParent(cur).ok().filter(|h| !h.is_invalid()));
        let Some(next) = next else { break };
        if next == cur {
            break;
        }
        cur = next;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anchored_prefers_below_flips_above_near_bottom_and_never_overlaps_bar_horizontally() {
        let work = rect(0, 0, 1920, 1080);
        let top_bar_btn = rect(100, 60, 28, 28);
        let below = Layout::anchored(top_bar_btn, work, 96, true, true);
        assert!(!below.above);
        assert!(below.screen.top >= top_bar_btn.bottom);
        let low_bar_btn = rect(100, 920, 28, 28);
        let above = Layout::anchored(low_bar_btn, work, 96, true, true);
        assert!(above.above);
        assert!(above.screen.bottom <= low_bar_btn.top);
    }
}
