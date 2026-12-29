//! DPI-scaled viewport layout and hit-testing for PinSettings Tab 3 (`节点`):
//! - Fixed top `3 × 2` pure-icon button grid
//! - Vertically scrollable 26 DIP single-row property list with front 19 DIP eye toggle column and 3px scrollbar.
use super::pin_node_inspector_model::{RowControl, TopSlot};
use windows::Win32::Foundation::{POINT, RECT};

pub(in crate::desktop) fn px(v: i32, dpi: u32) -> i32 {
    ((i64::from(v) * i64::from(dpi.max(96)) + 48) / 96) as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum HitPart {
    Top(TopSlot),
    RowEye(usize),
    RowBody(usize),
    RowStepUp(usize),
    RowStepDown(usize),
}

pub(in crate::desktop) struct Layout {
    pub top_divider_y: i32,
    pub top_cells: [RECT; 6],
    pub mid_divider_y: i32,
    pub list: RECT,
    pub row_h: i32,
    pub row_stride: i32,
    pub eye_w: i32,
    pub step_w: i32,
    pub scroll_track: RECT,
}

pub(in crate::desktop) fn compute_layout(client: RECT, row_count: usize, dpi: u32) -> Layout {
    let w = (client.right - client.left).max(px(60, dpi));
    let h = (client.bottom - client.top).max(px(80, dpi));
    let top_divider_y = px(2, dpi);
    let y0 = px(7, dpi);
    let btn_h = px(27, dpi);
    let gap = px(2, dpi);
    let col_w = ((w - gap * 2).max(3)) / 3;
    let col1 = col_w;
    let col2 = (w - col_w * 2 - gap * 2).max(1);

    let mut top_cells = [RECT::default(); 6];
    for r in 0..2 {
        let top = y0 + (r as i32) * (btn_h + px(3, dpi));
        let bottom = top + btn_h;
        let xs = [
            (0, col1),
            (col1 + gap, col1 + gap + col2),
            (col1 + gap + col2 + gap, w),
        ];
        for c in 0..3 {
            top_cells[r * 3 + c] = RECT {
                left: xs[c].0,
                top,
                right: xs[c].1,
                bottom,
            };
        }
    }

    let mid_divider_y = top_cells[5].bottom + px(5, dpi);
    let list_top = mid_divider_y + px(5, dpi);
    let list_bottom = (h - px(2, dpi)).max(list_top + px(16, dpi));
    let row_h = px(26, dpi);
    let row_stride = row_h + px(2, dpi);
    let content_h = (row_count as i32) * row_stride;
    let needs_scroll = content_h > (list_bottom - list_top);
    let sb_w = px(3, dpi).max(2);
    let list_right = if needs_scroll {
        (w - sb_w - px(2, dpi)).max(px(40, dpi))
    } else {
        w
    };

    Layout {
        top_divider_y,
        top_cells,
        mid_divider_y,
        list: RECT {
            left: 0,
            top: list_top,
            right: list_right,
            bottom: list_bottom,
        },
        row_h,
        row_stride,
        eye_w: px(19, dpi),
        step_w: px(13, dpi),
        scroll_track: RECT {
            left: w - sb_w,
            top: list_top,
            right: w,
            bottom: list_bottom,
        },
    }
}

pub(in crate::desktop) fn row_rect(layout: &Layout, idx: usize, scroll: i32) -> RECT {
    let top = layout.list.top + (idx as i32) * layout.row_stride - scroll;
    RECT {
        left: layout.list.left,
        top,
        right: layout.list.right,
        bottom: top + layout.row_h,
    }
}

pub(super) struct TriggerLayout {
    pub label: RECT,
    pub button: RECT,
    pub value: RECT,
    pub swatch: Option<(RECT, u32)>,
}

/// GDI and D2D must agree on the same rounded pixel boundaries, even with a scrollbar.
pub(super) fn trigger_layout(
    layout: &Layout,
    r: RECT,
    control: &RowControl,
    dpi: u32,
) -> TriggerLayout {
    let start = r.left + layout.eye_w;
    let button = RECT {
        left: (start + px(42, dpi))
            .min(r.right - px(78, dpi))
            .max(start + px(2, dpi)),
        top: r.top + px(3, dpi),
        right: r.right - px(3, dpi),
        bottom: r.bottom - px(3, dpi),
    };
    let swatch = if let RowControl::Trigger {
        swatch: Some(rgb), ..
    } = control
    {
        let size = px(12, dpi);
        let left = button.left + px(6, dpi);
        let top = (button.top + button.bottom - size) / 2;
        Some((
            RECT {
                left,
                top,
                right: left + size,
                bottom: top + size,
            },
            *rgb,
        ))
    } else {
        None
    };
    TriggerLayout {
        button,
        label: RECT {
            left: start + px(1, dpi),
            right: button.left - px(2, dpi),
            ..r
        },
        value: RECT {
            left: swatch.map_or(button.left, |(chip, _)| chip.right) + px(4, dpi),
            right: button.right - px(4, dpi),
            ..r
        },
        swatch,
    }
}

pub(super) fn value_split(layout: &Layout, row: RECT, dpi: u32) -> i32 {
    let left = row.left + layout.eye_w + px(1, dpi);
    left + ((row.right - left) * 42 / 100).max(px(26, dpi))
}

/// Open at the visible bottom of the clicked value cell, not the first list row.
pub(super) fn select_anchor(layout: &Layout, idx: usize, scroll: i32, dpi: u32) -> Option<POINT> {
    let row = row_rect(layout, idx, scroll);
    (row.bottom > layout.list.top && row.top < layout.list.bottom).then(|| POINT {
        x: value_split(layout, row, dpi) + px(2, dpi),
        y: row.bottom.min(layout.list.bottom),
    })
}

pub(in crate::desktop) fn edit_rect(layout: &Layout, idx: usize, scroll: i32, dpi: u32) -> RECT {
    let r = row_rect(layout, idx, scroll);
    let left = (r.left + layout.eye_w + px(28, dpi)).min(r.right - px(24, dpi));
    RECT {
        left,
        top: r.top + px(3, dpi),
        right: r.right - px(3, dpi),
        bottom: r.bottom - px(3, dpi),
    }
}

pub(in crate::desktop) fn hit_test(
    layout: &Layout,
    controls: &[&RowControl],
    scroll: i32,
    pt: POINT,
) -> Option<HitPart> {
    for (idx, rc) in layout.top_cells.iter().enumerate() {
        if pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom {
            return Some(HitPart::Top(TopSlot::ALL[idx]));
        }
    }
    if pt.x < layout.list.left
        || pt.x >= layout.list.right
        || pt.y < layout.list.top
        || pt.y >= layout.list.bottom
    {
        return None;
    }
    let rel_y = pt.y - layout.list.top + scroll;
    if rel_y < 0 {
        return None;
    }
    let idx = (rel_y / layout.row_stride) as usize;
    let in_row = rel_y % layout.row_stride;
    if idx >= controls.len() || in_row >= layout.row_h {
        return None;
    }
    if pt.x < layout.list.left + layout.eye_w {
        return Some(HitPart::RowEye(idx));
    }
    if matches!(controls[idx], RowControl::Number { .. })
        && pt.x >= layout.list.right - layout.step_w
    {
        return Some(if in_row < layout.row_h / 2 {
            HitPart::RowStepUp(idx)
        } else {
            HitPart::RowStepDown(idx)
        });
    }
    Some(HitPart::RowBody(idx))
}

pub(in crate::desktop) fn scrollbar_metrics(
    layout: &Layout,
    row_count: usize,
    scroll: i32,
    dpi: u32,
) -> Option<(RECT, RECT, i32, i32)> {
    let list_h = (layout.list.bottom - layout.list.top).max(1);
    let content_h = (row_count as i32) * layout.row_stride;
    if content_h <= list_h {
        return None;
    }
    let min_thumb = px(16, dpi).min(list_h);
    let thumb_h = ((i64::from(list_h) * i64::from(list_h)) / i64::from(content_h))
        .clamp(i64::from(min_thumb), i64::from(list_h)) as i32;
    let max_scroll = (content_h - list_h).max(1);
    let travel = (list_h - thumb_h).max(0);
    let thumb_y = layout.scroll_track.top
        + ((i64::from(scroll.clamp(0, max_scroll)) * i64::from(travel)) / i64::from(max_scroll))
            as i32;
    let hit_track = RECT {
        left: layout.list.right,
        top: layout.scroll_track.top,
        right: layout.scroll_track.right,
        bottom: layout.scroll_track.bottom,
    };
    let thumb = RECT {
        left: layout.scroll_track.left,
        top: thumb_y,
        right: layout.scroll_track.right,
        bottom: thumb_y + thumb_h,
    };
    Some((hit_track, thumb, max_scroll, travel))
}
