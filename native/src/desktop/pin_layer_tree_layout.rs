//! DPI-scaled full-panel geometry and hit-testing for the Pin-attached Godot-style SceneTree tab.
use crate::editor::scene_tree::{DropZone, FlatSceneRow, SceneNodeId};
use windows::Win32::Foundation::{POINT, RECT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum HitPart {
    Row(usize),
    Expand(usize),
    Eye(usize),
    Lock(usize),
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct Snapshot {
    pub rows: Vec<FlatSceneRow>,
    pub scroll: i32,
    pub hover: Option<HitPart>,
    pub dragging: Option<SceneNodeId>,
    pub drop_hint: Option<(usize, DropZone)>,
}

pub(in crate::desktop) struct Layout {
    pub top_divider_y: i32,
    pub tree: RECT,
    pub row_h: i32,
}

pub(in crate::desktop) fn px(v: i32, dpi: u32) -> i32 {
    (v * dpi.max(96) as i32 + 48) / 96
}

pub(in crate::desktop) fn compute_layout(client: RECT, dpi: u32) -> Layout {
    let sec_pad = px(4, dpi);
    let top_divider_y = (client.top + sec_pad).min(client.bottom);
    let tree_top = (client.top + sec_pad * 2).min(client.bottom);
    let tree_bottom = (client.bottom - sec_pad).max(tree_top);

    Layout {
        top_divider_y,
        tree: RECT {
            left: client.left,
            top: tree_top,
            right: client.right,
            bottom: tree_bottom,
        },
        row_h: px(26, dpi).max(20),
    }
}

pub(in crate::desktop) fn row_indent(tree_left: i32, depth: usize, dpi: u32) -> i32 {
    tree_left + px(4 + (depth.min(7) as i32) * 14, dpi)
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
        assert_eq!(l.tree.bottom, 400 - px(4, dpi));
        let x = row_indent(10, 1, dpi);
        assert_eq!(x, 10 + px(18, dpi));
        assert_eq!(row_indent(10, 2, dpi), 10 + px(32, dpi));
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

pub(in crate::desktop) fn hit_test(
    layout: &Layout,
    rows: &[FlatSceneRow],
    scroll: i32,
    pt: POINT,
    dpi: u32,
) -> Option<HitPart> {
    if pt.x >= layout.tree.left
        && pt.x < layout.tree.right
        && pt.y >= layout.tree.top
        && pt.y < layout.tree.bottom
    {
        let rel_y = pt.y - layout.tree.top + scroll;
        if rel_y >= 0 {
            let idx = (rel_y / layout.row_h) as usize;
            if let Some(row) = rows.get(idx) {
                let lock_left = layout.tree.right - px(16, dpi);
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
