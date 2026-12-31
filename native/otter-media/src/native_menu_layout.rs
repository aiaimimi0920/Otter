//! Shared pixel layout for lists/three-column cards; drawing, hit tests, submenu anchors, and UIA use the same rectangles.
use windows::Win32::Foundation::RECT;

#[path = "native_menu_panel_columns.rs"]
pub mod columns;
#[path = "native_menu_scrollbar.rs"]
pub mod scrollbar;

/// Bound shared by gallery admission and scroll calculations.
pub const MAX_GALLERY_ITEMS: usize = 4096;

pub struct Page {
    pub layout: Layout,
    pub visible: usize,
    pub height: i32,
    pub scroll_width: i32,
}

/// Only inspect separators for complete lists. Scrolling must not resize the page.
pub fn page(
    row: i32,
    height: i32,
    gallery: bool,
    tray: bool,
    separators: impl ExactSizeIterator<Item = bool>,
) -> Page {
    let height = height.max(1);
    let mut layout = Layout {
        separators: 0,
        columns: if gallery { 3 } else { 1 },
        row: (if gallery { row * 80 / 28 } else { row }).clamp(1, height),
    };
    let available = (height / layout.row) as usize;
    let limit = if gallery {
        5
    } else if tray {
        64
    } else {
        20
    };
    let count = separators.len();
    let mut rows = count
        .div_ceil(layout.columns)
        .clamp(1, available.min(limit));
    if !gallery && count <= limit {
        for (index, separator) in separators.enumerate() {
            if separator {
                layout.separators |= 1u64 << index;
            }
        }
        if layout.height(count) <= height {
            rows = count.max(1);
        } else {
            layout.separators = 0;
        }
    }
    Page {
        layout,
        visible: rows * layout.columns,
        height: layout.height(rows),
        scroll_width: if !gallery && rows < count {
            (layout.row / 3).clamp(6, 24)
        } else {
            0
        },
    }
}

/// Host-created layouts use one or three columns and a positive pixel row.
#[derive(Clone, Copy)]
pub struct Layout {
    pub columns: usize,
    pub row: i32,
    // Full, non-scrolling lists have at most 64 slots. Scrollable pages use
    // uniform rows so changing the first visible command never resizes a page.
    pub separators: u64,
}
impl Layout {
    pub fn height(self, rows: usize) -> i32 {
        let before = 1u64.checked_shl(rows as u32).unwrap_or(0).wrapping_sub(1);
        let compact = (self.separators & before).count_ones() as i32;
        rows as i32 * self.row - compact * (self.row - (self.row / 3).max(1))
    }
    pub fn delete_rect(self, slot: usize, width: i32) -> RECT {
        let card = self.rect(slot, width);
        let inset = (self.row / 20).max(1);
        let size = (self.row / 4)
            .max(1)
            .min((card.right - card.left - inset * 2).max(0));
        RECT {
            left: card.right - inset - size,
            right: card.right - inset,
            top: card.top + inset,
            bottom: card.top + inset + size,
        }
    }
    pub fn align(self, index: usize) -> usize {
        index / self.columns * self.columns
    }
    pub fn rect(self, slot: usize, width: i32) -> RECT {
        let column = (slot % self.columns) as i32;
        let row = slot / self.columns;
        let top = self.height(row);
        let columns = self.columns as i32;
        let gap = if self.columns == 1 {
            0
        } else {
            (self.row / 16).max(1)
        };
        RECT {
            left: width * column / columns + gap,
            right: (width * (column + 1) / columns - gap).max(width * column / columns + gap),
            top: top + gap,
            bottom: self.height(row + 1) - gap,
        }
    }
    pub fn hit(self, x: i32, y: i32, width: i32, count: usize) -> Option<usize> {
        if x < 0 || x >= width || y < 0 || width <= 0 {
            return None;
        }
        if self.separators != 0 {
            return (0..count.min(64)).find(|slot| y < self.height(slot + 1));
        }
        let slot = y as usize / self.row as usize * self.columns
            + ((x as i64 * self.columns as i64 / i64::from(width)) as usize);
        let rect = self.rect(slot, width);
        (slot < count && x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom)
            .then_some(slot)
    }
    pub fn max_first(self, count: usize, visible: usize) -> usize {
        count
            .div_ceil(self.columns)
            .saturating_sub(visible / self.columns)
            * self.columns
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_budget_compacts_only_complete_lists_and_keeps_whole_gallery_rows() {
        for (case, count, height, gallery, tray, expected) in [
            ("empty", 0, 0, false, false, (1, 1, 0, 0)),
            ("compact", 16, 429, false, false, (16, 429, 0, 1)),
            ("scroll", 16, 428, false, false, (15, 420, 9, 0)),
            ("list cap", 21, 2000, false, false, (20, 560, 9, 0)),
            ("tray cap", 65, 2000, false, true, (64, 1792, 9, 0)),
            ("gallery cap", 16, 2000, true, true, (15, 400, 0, 0)),
            ("partial row", 7, 240, true, false, (9, 240, 0, 0)),
        ] {
            let page = page(28, height, gallery, tray, (0..count).map(|i| i == 0));
            assert_eq!(
                (
                    page.visible,
                    page.height,
                    page.scroll_width,
                    page.layout.separators
                ),
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn last_tray_separator_uses_the_high_bit_and_matches_hit_testing() {
        let page = page(28, 1800, false, true, (0..64).map(|i| i == 63));
        assert_eq!(page.layout.separators, 1 << 63);
        assert_eq!(page.height, 63 * 28 + 9);
        assert_eq!(page.layout.hit(1, page.height - 1, 100, 64), Some(63));
        assert_eq!(page.layout.hit(1, page.height, 100, 64), None);
    }

    #[test]
    fn delete_button_stays_inside_the_selection_border_at_each_scale() {
        for dpi in [96, 120, 144, 192, 288] {
            let layout = Layout {
                separators: 0,
                columns: 3,
                row: 80 * dpi / 96,
            };
            let width = 248 * dpi / 96;
            let border = (2 * dpi + 48) / 96;
            for slot in 0..15 {
                let card = layout.rect(slot, width);
                let button = layout.delete_rect(slot, width);
                assert!(button.left >= card.left + border);
                assert!(button.top > card.top + border);
                assert!(button.right < card.right - border);
                assert!(button.bottom <= card.bottom - border);
                assert_eq!(button.right - button.left, layout.row / 4);
                assert_eq!(button.bottom - button.top, layout.row / 4);
                assert_eq!(layout.hit(button.left, button.top, width, 15), Some(slot));
            }
        }
    }
    #[test]
    fn three_cards_share_a_row_and_gaps_or_empty_last_slots_do_not_activate() {
        for scale in [1, 2, 3] {
            let layout = Layout {
                separators: 0,
                columns: 3,
                row: 80 * scale,
            };
            let width = 248 * scale;
            for slot in 0..7 {
                let rect = layout.rect(slot, width);
                assert_eq!(
                    layout.hit(
                        (rect.left + rect.right) / 2,
                        (rect.top + rect.bottom) / 2,
                        width,
                        7
                    ),
                    Some(slot)
                );
            }
            assert_eq!(layout.rect(0, width).top, layout.rect(2, width).top);
            assert!(layout.rect(3, width).top > layout.rect(2, width).bottom);
            assert_eq!(layout.hit(0, 10, width, 7), None);
            let missing = layout.rect(7, width);
            assert_eq!(
                layout.hit(missing.left + 1, missing.top + 1, width, 7),
                None
            );
            assert_eq!(layout.max_first(25, 12), 15);
            assert_eq!(layout.align(16), 15);
        }
    }
}
