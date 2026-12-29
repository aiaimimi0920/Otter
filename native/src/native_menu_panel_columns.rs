//! Clip markers, labels, shortcuts, and arrows separately; shortcuts cannot overlap labels on narrow panels.
use super::*;
pub(super) struct Columns {
    pub mark: RECT,
    pub label: RECT,
    pub shortcut: RECT,
    pub check: RECT,
    pub arrow: RECT,
}
// Only thumbnails affect the whole page. A long label never pays for a
// different command's right-aligned shortcut or submenu indicator.
pub(super) struct Metrics {
    padding: i32,
    mark: i32,
    gap: i32,
    check: i32,
    arrow: i32,
}
impl Metrics {
    pub(super) fn new(dpi: u32, slim: bool, thumbnails: bool, row: &Row) -> Self {
        let indicator = font::scaled(16, dpi);
        Self {
            padding: font::scaled(10, dpi),
            mark: if thumbnails { font::scaled(22, dpi) } else { 0 },
            gap: font::scaled(if slim { 8 } else { 16 }, dpi),
            check: if row.checked && row.thumbnail.is_none() {
                indicator
            } else {
                0
            },
            arrow: if row.submenu { indicator } else { 0 },
        }
    }
    pub(super) fn width(&self, label: i32, shortcut: i32) -> i32 {
        self.padding * 2
            + self.mark
            + label
            + self.check
            + self.arrow
            + if shortcut > 0 { self.gap + shortcut } else { 0 }
    }

    pub(super) fn columns(&self, rect: RECT, shortcut: i32) -> Columns {
        let padding = self.padding.min((rect.right - rect.left).max(0) / 2);
        let left = rect.left + padding;
        let right = rect.right - padding;
        let mark = RECT {
            left,
            right: (left + self.mark).min(right),
            ..rect
        };
        let arrow = RECT {
            left: (right - self.arrow).max(mark.right),
            right,
            ..rect
        };
        let check = RECT {
            left: (arrow.left - self.check).max(mark.right),
            right: arrow.left,
            ..rect
        };
        let gap = self.gap;
        let available = (check.left - mark.right - gap).max(0);
        let width = if shortcut > available {
            available / 2
        } else {
            shortcut
        };
        let shortcut = RECT {
            left: check.left - width,
            right: check.left,
            ..rect
        };
        let label = RECT {
            left: mark.right,
            right: (shortcut.left - if width > 0 { gap } else { 0 }).max(mark.right),
            ..rect
        };
        Columns {
            mark,
            label,
            shortcut,
            check,
            arrow,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_and_scaled_columns_remain_ordered_and_inside_row() {
        for dpi in [96, 144, 192, 288] {
            for width in [1, 10, 40, 120, 320, 960] {
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: font::scaled(28, dpi),
                };
                let metrics = Metrics {
                    padding: font::scaled(10, dpi),
                    mark: 0,
                    gap: font::scaled(16, dpi),
                    check: font::scaled(16, dpi),
                    arrow: font::scaled(16, dpi),
                };
                let layout = metrics.columns(rect, 9999);
                let all = [
                    layout.mark,
                    layout.label,
                    layout.shortcut,
                    layout.check,
                    layout.arrow,
                ];
                for item in all {
                    assert!(item.left >= 0 && item.left <= item.right && item.right <= width);
                }
                for pair in all.windows(2) {
                    assert!(pair[0].right <= pair[1].left);
                }
                if width == 320 {
                    let normal = metrics.columns(rect, 24);
                    assert_eq!(normal.shortcut.right - normal.shortcut.left, 24);
                    assert!(normal.label.right > normal.label.left);
                    assert!(normal.label.right < normal.shortcut.left);
                    let no_shortcut = metrics.columns(rect, 0);
                    assert_eq!(no_shortcut.shortcut.left, no_shortcut.shortcut.right);
                    assert_eq!(no_shortcut.label.right, no_shortcut.check.left);
                    assert_eq!(normal.label.left, font::scaled(10, dpi));
                    assert!(normal.check.right > normal.check.left);
                }
            }
        }
    }
}
