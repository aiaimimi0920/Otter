//! Clip markers, labels, shortcuts, and arrows separately; shortcuts cannot overlap labels on narrow panels.
use super::*;
pub(super) struct Columns {
    pub mark: RECT,
    pub label: RECT,
    pub shortcut: RECT,
    pub arrow: RECT,
}
#[cfg(test)]
pub(super) fn columns(rect: RECT, dpi: u32, shortcut: i32) -> Columns {
    columns_with(rect, dpi, shortcut, false)
}

pub(super) fn columns_with(rect: RECT, dpi: u32, shortcut: i32, slim: bool) -> Columns {
    let pad_dip = if slim { 10 } else { 8 };
    let padding = font::scaled(pad_dip, dpi).min((rect.right - rect.left).max(0) / 2);
    let left = rect.left + padding;
    let right = rect.right - padding;
    let mark_w = if slim { 0 } else { font::scaled(22, dpi) };
    let arrow_w = if slim { 0 } else { font::scaled(18, dpi) };
    let mark = RECT {
        left,
        right: (left + mark_w).min(right),
        ..rect
    };
    let arrow = RECT {
        left: (right - arrow_w).max(mark.right),
        right,
        ..rect
    };
    let gap = font::scaled(8, dpi);
    let available = (arrow.left - mark.right - gap).max(0);
    let width = shortcut.max(0).min(available / 2);
    let shortcut = RECT {
        left: arrow.left - width,
        right: arrow.left,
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
        arrow,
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
                let layout = columns(rect, dpi, 9999);
                let all = [layout.mark, layout.label, layout.shortcut, layout.arrow];
                for item in all {
                    assert!(item.left >= 0 && item.left <= item.right && item.right <= width);
                }
                for pair in all.windows(2) {
                    assert!(pair[0].right <= pair[1].left);
                }
                if width == 320 {
                    let normal = columns(rect, dpi, 24);
                    assert_eq!(normal.shortcut.right - normal.shortcut.left, 24);
                    assert!(normal.label.right > normal.label.left);
                    assert!(normal.label.right < normal.shortcut.left);
                    let no_shortcut = columns(rect, dpi, 0);
                    assert_eq!(no_shortcut.shortcut.left, no_shortcut.shortcut.right);
                    assert_eq!(no_shortcut.label.right, no_shortcut.arrow.left);
                }
            }
        }
    }
}
