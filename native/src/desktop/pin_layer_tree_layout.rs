//! DPI-scaled full-panel geometry and hit-testing for the Pin-attached Godot-style SceneTree tab.
use crate::editor::scene_tree::{DropZone, FlatSceneRow, SceneNodeId};
use windows::Win32::Foundation::{POINT, RECT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Action {
    New,
    Merge,
    Delete,
}

impl Action {
    pub const ALL: [Self; 3] = [Self::New, Self::Merge, Self::Delete];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum HitPart {
    Row(usize),
    Expand(usize),
    Eye(usize),
    Lock(usize),
    Button(Action),
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct Snapshot {
    pub rows: Vec<FlatSceneRow>,
    pub scroll: i32,
    pub hover: Option<HitPart>,
    pub dragging: Option<SceneNodeId>,
    pub drop_hint: Option<(usize, DropZone)>,
    pub enabled: [bool; 3],
    pub pressed: Option<Action>,
}

pub(in crate::desktop) struct Layout {
    pub top_divider_y: i32,
    pub tree: RECT,
    pub row_h: i32,
    pub buttons: [RECT; 3],
}

pub(in crate::desktop) fn px(v: i32, dpi: u32) -> i32 {
    (v * dpi.max(96) as i32 + 48) / 96
}

pub(in crate::desktop) fn compute_layout(client: RECT, dpi: u32) -> Layout {
    let sec_pad = px(4, dpi);
    let top_divider_y = (client.top + sec_pad).min(client.bottom);
    let tree_top = (client.top + sec_pad * 2).min(client.bottom);
    let bottom = (client.bottom - sec_pad).max(tree_top);
    let top = (bottom - px(28, dpi)).max(tree_top);
    let tree_bottom = (top - px(8, dpi)).max(tree_top);
    let gap = px(6, dpi);
    let left = client.left + sec_pad;
    let width = (client.right - sec_pad - left - gap * 2).max(0);

    Layout {
        top_divider_y,
        tree: RECT {
            left: client.left,
            top: tree_top,
            right: client.right,
            bottom: tree_bottom,
        },
        row_h: px(26, dpi).max(20),
        buttons: std::array::from_fn(|i| {
            let i = i as i32;
            RECT {
                left: left + (width * i) / 3 + gap * i,
                right: left + (width * (i + 1)) / 3 + gap * i,
                top,
                bottom,
            }
        }),
    }
}

// Bound the guide columns, not the logical depth: even linked rows with a
// scrollbar need space for a label, disclosure, kind, eye and lock at 164 DIP.
pub(super) const GUIDE_DEPTH: usize = 3;
pub(in crate::desktop) fn row_indent(tree_left: i32, depth: usize, dpi: u32) -> i32 {
    tree_left + px(4 + (depth.min(GUIDE_DEPTH) as i32) * 9, dpi)
}

pub(in crate::desktop) fn label_rect(rr: RECT, row: &FlatSceneRow, dpi: u32) -> RECT {
    let icons = if row.id == SceneNodeId::Root { 16 } else { 32 };
    let link = if row.link_color.is_some() { 14 } else { 0 };
    RECT {
        left: row_indent(rr.left, row.depth, dpi) + px(27, dpi),
        right: rr.right - px(icons + link, dpi),
        ..rr
    }
}

pub(in crate::desktop) fn button_at(layout: &Layout, pt: POINT) -> Option<Action> {
    Action::ALL.into_iter().find(|&button| {
        let r = layout.buttons[button as usize];
        pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
    })
}

pub(in crate::desktop) fn compute_drop_hint(
    layout: &Layout,
    rows: &[FlatSceneRow],
    scroll: i32,
    source_id: &SceneNodeId,
    pt: POINT,
) -> Option<(usize, DropZone)> {
    let r = layout.tree;
    if pt.x < r.left || pt.x >= r.right || pt.y < r.top || pt.y >= r.bottom {
        return None;
    }
    let rel_y = pt.y - r.top + scroll;
    let idx = (rel_y / layout.row_h) as usize;
    let target = rows.get(idx)?;
    if &target.id == source_id {
        return None;
    }
    if let Some(src_idx) = rows.iter().position(|r| &r.id == source_id) {
        if idx > src_idx
            && rows[src_idx + 1..=idx]
                .iter()
                .all(|r| r.depth > rows[src_idx].depth)
        {
            return None;
        }
    }
    if target.id == SceneNodeId::Root {
        return Some((idx, DropZone::Inside));
    }
    let within = (rel_y % layout.row_h) as f32 / layout.row_h as f32;
    let zone = if within < 0.33 {
        DropZone::Before
    } else if within > 0.67 {
        DropZone::After
    } else {
        DropZone::Inside
    };
    Some((idx, zone))
}

#[test]
fn godot_columns_and_disclosure_hit_box_scale_in_dips() {
    use crate::{
        editor::{Editor, Tool},
        viewport::Point,
    };
    let mut e = Editor::default();
    for x in [1., 9.] {
        e.begin(Tool::Brush, Point { x, y: 2. }).unwrap();
        assert!(e.commit());
    }
    let ids = e.flatten_scene_rows("", "");
    e.move_scene_node(&ids[2].id, &ids[1].id, DropZone::Inside)
        .unwrap();
    let rows = e.flatten_scene_rows("", "");
    for dpi in [96, 120, 144, 192] {
        let l = compute_layout(
            RECT {
                left: 10,
                top: 0,
                right: 420,
                bottom: 400,
            },
            dpi,
        );
        assert_eq!(l.tree.bottom, 400 - px(40, dpi));
        let x = row_indent(10, 1, dpi);
        assert_eq!(x, 10 + px(13, dpi));
        assert_eq!(row_indent(10, 2, dpi), 10 + px(22, dpi));
        let hit = |x| {
            hit_test(
                &l,
                &rows,
                0,
                POINT {
                    x,
                    y: l.tree.top + l.row_h + 1,
                },
                dpi,
            )
        };
        assert_eq!(hit(x), Some(HitPart::Expand(1)));
        assert_eq!(hit(x + px(13, dpi) - 1), Some(HitPart::Expand(1)));
        assert_eq!(hit(x + px(13, dpi)), Some(HitPart::Row(1)));
    }
}

#[test]
fn deep_linked_labels_and_fixed_actions_survive_scroll_and_fractional_dpi() {
    use crate::{
        editor::{Editor, Tool},
        viewport::Point,
    };
    let mut e = Editor::default();
    e.begin(Tool::Brush, Point { x: 1., y: 2. }).unwrap();
    assert!(e.commit());
    let mut rows = e.flatten_scene_rows("", "");
    rows[1].link_color = Some(0x0099cc);
    for dpi in [96, 120, 144, 192, 384] {
        let layout = compute_layout(
            RECT {
                right: px(156, dpi),
                bottom: px(235, dpi),
                ..Default::default()
            },
            dpi,
        );
        let (track, _, scroll, _) = scrollbar_metrics(&layout, 100, 0, dpi).unwrap();
        for depth in [3, 4, 64] {
            rows[1].depth = depth;
            let rr = RECT {
                right: track.left,
                ..layout.tree
            };
            let label = label_rect(rr, &rows[1], dpi);
            assert!(
                label.right - label.left >= px(40, dpi),
                "depth={depth} dpi={dpi} label={label:?}"
            );
            assert_eq!(label.left, row_indent(rr.left, 3, dpi) + px(27, dpi));
        }
        let first = layout.buttons[0];
        for action in Action::ALL {
            let rect = layout.buttons[action as usize];
            assert!(((rect.right - rect.left) - (first.right - first.left)).abs() <= 1);
            assert_eq!(rect.bottom - rect.top, px(28, dpi));
            assert_eq!(rect.top, track.bottom + px(8, dpi));
            let pt = POINT {
                x: (rect.left + rect.right) / 2,
                y: rect.top + 1,
            };
            assert_eq!(
                hit_test(&layout, &rows, scroll, pt, dpi),
                Some(HitPart::Button(action))
            );
            assert!(scrollbar_press(&layout, 100, scroll, pt, dpi).is_none());
            assert_eq!(compute_drop_hint(&layout, &rows, 0, &rows[1].id, pt), None);
        }
    }
}

#[test]
fn scrollbar_press_drag_and_lock_column_stay_disjoint_when_overflowing() {
    use crate::{
        editor::{Editor, Tool},
        viewport::Point,
    };
    let mut e = Editor::default();
    for i in 0..16 {
        e.begin(
            Tool::Brush,
            Point {
                x: i as f32,
                y: 2.0,
            },
        )
        .unwrap();
        assert!(e.commit());
    }
    let rows = e.flatten_scene_rows("", "");
    let l = compute_layout(
        RECT {
            left: 0,
            top: 0,
            right: 160,
            bottom: 140,
        },
        96,
    );
    let (track, thumb, max_s, travel) =
        scrollbar_metrics(&l, rows.len(), 0, 96).expect("overflowing tree must have scrollbar");
    let sb_x = (track.left + track.right) / 2;
    let row_y = l.tree.top + l.row_h / 2;

    // Clicking on scrollbar must NOT hit Lock column.
    assert_eq!(
        hit_test(&l, &rows, 0, POINT { x: sb_x, y: row_y }, 96),
        None
    );
    assert_eq!(
        hit_test(
            &l,
            &rows,
            0,
            POINT {
                x: track.left - 2,
                y: row_y
            },
            96
        ),
        Some(HitPart::Lock(0))
    );

    // Pressing thumb initiates drag and dragging reaches max_s.
    let thumb_mid = (thumb.top + thumb.bottom) / 2;
    let Some(ScrollHit::Drag(sy, ss)) = scrollbar_press(
        &l,
        rows.len(),
        0,
        POINT {
            x: sb_x,
            y: thumb_mid,
        },
        96,
    ) else {
        panic!("expected thumb drag");
    };
    assert_eq!(
        scrollbar_drag_to(&l, rows.len(), (sy, ss), thumb_mid + travel + 10, 96),
        Some(max_s)
    );
}

// At 400% scaling this narrow viewport leaves a one-pixel thumb travel.
// Capture can continue beyond the window when dragging across several monitors.
#[test]
fn short_tree_long_drag_clamps_to_the_direction_of_motion() {
    let layout = compute_layout(
        RECT {
            left: 0,
            top: 0,
            right: 400,
            bottom: 121 + px(36, 384),
        },
        384,
    );
    let (_, _, max, travel) = scrollbar_metrics(&layout, 4096, 0, 384).unwrap();
    assert_eq!(travel, 1);
    assert_eq!(
        scrollbar_drag_to(&layout, 4096, (50, 0), 8250, 384),
        Some(max)
    );
    assert_eq!(
        scrollbar_drag_to(&layout, 4096, (50, max), -8150, 384),
        Some(0)
    );
}

pub(in crate::desktop) fn scrollbar_metrics(
    layout: &Layout,
    row_count: usize,
    scroll: i32,
    dpi: u32,
) -> Option<(RECT, RECT, i32, i32)> {
    let view_h = (layout.tree.bottom - layout.tree.top).max(1);
    let content_h = (row_count as i32) * layout.row_h;
    if content_h <= view_h {
        return None;
    }
    let thumb_h = ((i64::from(view_h) * i64::from(view_h)) / i64::from(content_h))
        .clamp(i64::from(px(18, dpi).min(view_h)), i64::from(view_h)) as i32;
    let max_scroll = (content_h - view_h).max(1);
    let travel = (view_h - thumb_h).max(0);
    let thumb_y = layout.tree.top
        + ((i64::from(scroll.clamp(0, max_scroll)) * i64::from(travel)) / i64::from(max_scroll))
            as i32;
    let row_right = (layout.tree.right - px(6, dpi)).max(layout.tree.left + 8);
    let hit_track = RECT {
        left: row_right,
        top: layout.tree.top,
        right: layout.tree.right,
        bottom: layout.tree.bottom,
    };
    let thumb = RECT {
        left: layout.tree.right - px(3, dpi),
        top: thumb_y,
        right: layout.tree.right,
        bottom: thumb_y + thumb_h,
    };
    Some((hit_track, thumb, max_scroll, travel))
}

pub(in crate::desktop) enum ScrollHit {
    Drag(i32, i32),
    Jump(i32),
}

pub(in crate::desktop) fn scrollbar_press(
    layout: &Layout,
    row_count: usize,
    scroll: i32,
    pt: POINT,
    dpi: u32,
) -> Option<ScrollHit> {
    let (track, thumb, max_s, _) = scrollbar_metrics(layout, row_count, scroll, dpi)?;
    if pt.x < track.left || pt.x >= track.right || pt.y < track.top || pt.y >= track.bottom {
        return None;
    }
    if pt.y >= thumb.top && pt.y < thumb.bottom {
        Some(ScrollHit::Drag(pt.y, scroll))
    } else {
        let page = (layout.tree.bottom - layout.tree.top).max(layout.row_h);
        let next = if pt.y < thumb.top {
            scroll.saturating_sub(page)
        } else {
            scroll.saturating_add(page)
        }
        .clamp(0, max_s);
        Some(ScrollHit::Jump(next))
    }
}

pub(in crate::desktop) fn scrollbar_drag_to(
    layout: &Layout,
    row_count: usize,
    (start_y, start_s): (i32, i32),
    y: i32,
    dpi: u32,
) -> Option<i32> {
    let (_, _, max_s, travel) = scrollbar_metrics(layout, row_count, start_s, dpi)?;
    crate::desktop::scrollbar_motion::offset(start_y, start_s, y, max_s, travel)
}

pub(in crate::desktop) fn hit_test(
    layout: &Layout,
    rows: &[FlatSceneRow],
    scroll: i32,
    pt: POINT,
    dpi: u32,
) -> Option<HitPart> {
    if let Some(action) = button_at(layout, pt) {
        return Some(HitPart::Button(action));
    }
    let view_h = (layout.tree.bottom - layout.tree.top).max(1);
    let has_scroll = (rows.len() as i32) * layout.row_h > view_h;
    let row_right = if has_scroll {
        (layout.tree.right - px(6, dpi)).max(layout.tree.left + 8)
    } else {
        layout.tree.right
    };
    if pt.x >= layout.tree.left
        && pt.x < row_right
        && pt.y >= layout.tree.top
        && pt.y < layout.tree.bottom
    {
        let rel_y = pt.y - layout.tree.top + scroll;
        if rel_y >= 0 {
            let idx = (rel_y / layout.row_h) as usize;
            if let Some(row) = rows.get(idx) {
                let lock_left = row_right - px(16, dpi);
                let eye_left = lock_left - px(16, dpi);
                if pt.x >= lock_left {
                    return Some(HitPart::Lock(idx));
                }
                if row.id != SceneNodeId::Root && pt.x >= eye_left && pt.x < lock_left {
                    return Some(HitPart::Eye(idx));
                }
                let indent = row_indent(layout.tree.left, row.depth, dpi);
                if row.has_children && pt.x >= indent && pt.x < indent + px(13, dpi) {
                    return Some(HitPart::Expand(idx));
                }
                return Some(HitPart::Row(idx));
            }
        }
    }
    None
}
