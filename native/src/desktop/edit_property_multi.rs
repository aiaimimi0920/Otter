//! Secondary edit-strip controls for multi-selected annotations: 6 edge/center alignments,
//! 2 equal-gap distributions (3+ items), and persistent Group/Ungroup toggle.
use super::Canvas;
use crate::editor::align::AlignOp;
use neuro_mini_ui::{Icon, PropertyField as Field, PropertyKind as Kind};

pub(in crate::desktop) const ALIGN_LEFT: u16 = 60;
pub(in crate::desktop) const ALIGN_CENTER_H: u16 = 61;
pub(in crate::desktop) const ALIGN_RIGHT: u16 = 62;
pub(in crate::desktop) const ALIGN_TOP: u16 = 63;
pub(in crate::desktop) const ALIGN_CENTER_V: u16 = 64;
pub(in crate::desktop) const ALIGN_BOTTOM: u16 = 65;
pub(in crate::desktop) const DISTRIBUTE_H: u16 = 66;
pub(in crate::desktop) const DISTRIBUTE_V: u16 = 67;
pub(in crate::desktop) const GROUP_TOGGLE: u16 = 68;

pub(in crate::desktop) fn handles(id: u16) -> bool {
    (ALIGN_LEFT..=GROUP_TOGGLE).contains(&id)
}

fn btn(id: u16, label: &'static str, svg: &'static str, active: bool) -> Field {
    Field {
        id,
        label: crate::ui_text::text(label),
        icon: Some(Icon::svg(svg)),
        kind: Kind::Action {
            value: String::new(),
            active,
            width: 28,
        },
    }
}

pub(super) fn fields(c: &Canvas) -> Vec<Field> {
    let indices = c.selected_indices_ref();
    if indices.len() < 2 {
        return Vec::new();
    }
    let grouped = c.editor.selection_is_grouped(indices);
    let mut out = vec![
        btn(
            ALIGN_LEFT,
            "edit-align-left",
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 4v16"/><rect x="8" y="6" width="11" height="4.5" rx="1"/><rect x="8" y="13.5" width="7" height="4.5" rx="1"/></svg>"#,
            false,
        ),
        btn(
            ALIGN_CENTER_H,
            "edit-align-center",
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M12 3v18"/><rect x="5.5" y="6" width="13" height="4.5" rx="1"/><rect x="8" y="13.5" width="8" height="4.5" rx="1"/></svg>"#,
            false,
        ),
        btn(
            ALIGN_RIGHT,
            "edit-align-right",
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M20 4v16"/><rect x="5" y="6" width="11" height="4.5" rx="1"/><rect x="9" y="13.5" width="7" height="4.5" rx="1"/></svg>"#,
            false,
        ),
        btn(
            ALIGN_TOP,
            "edit-align-top",
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 4h16"/><rect x="6" y="8" width="4.5" height="11" rx="1"/><rect x="13.5" y="8" width="4.5" height="7" rx="1"/></svg>"#,
            false,
        ),
        btn(
            ALIGN_CENTER_V,
            "edit-align-middle",
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M3 12h18"/><rect x="6" y="5.5" width="4.5" height="13" rx="1"/><rect x="13.5" y="8" width="4.5" height="8" rx="1"/></svg>"#,
            false,
        ),
        btn(
            ALIGN_BOTTOM,
            "edit-align-bottom",
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 20h16"/><rect x="6" y="5" width="4.5" height="11" rx="1"/><rect x="13.5" y="9" width="4.5" height="7" rx="1"/></svg>"#,
            false,
        ),
    ];
    if indices.len() >= 3 {
        out.push(btn(
            DISTRIBUTE_H,
            "edit-distribute-horizontal",
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 4v16M20 4v16"/><rect x="9.5" y="7" width="5" height="10" rx="1"/></svg>"#,
            false,
        ));
        out.push(btn(
            DISTRIBUTE_V,
            "edit-distribute-vertical",
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 4h16M4 20h16"/><rect x="7" y="9.5" width="10" height="5" rx="1"/></svg>"#,
            false,
        ));
    }
    out.push(btn(
        GROUP_TOGGLE,
        if grouped {
            "edit-ungroup-annotations"
        } else {
            "edit-group-annotations"
        },
        r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="3.5" width="17" height="17" rx="2" stroke-dasharray="3 2.5"/><rect x="7" y="7" width="4.5" height="4.5" rx="0.8"/><rect x="12.5" y="12.5" width="4.5" height="4.5" rx="0.8"/></svg>"#,
        grouped,
    ));
    out
}

pub(in crate::desktop) fn execute(c: &mut Canvas, id: u16) -> bool {
    c.cancel_gesture();
    let indices = c.selected_indices();
    if indices.len() < 2 {
        return false;
    }
    let changed = match id {
        ALIGN_LEFT => c
            .editor
            .align_many(&indices, AlignOp::Left)
            .unwrap_or(false),
        ALIGN_CENTER_H => c
            .editor
            .align_many(&indices, AlignOp::CenterH)
            .unwrap_or(false),
        ALIGN_RIGHT => c
            .editor
            .align_many(&indices, AlignOp::Right)
            .unwrap_or(false),
        ALIGN_TOP => c.editor.align_many(&indices, AlignOp::Top).unwrap_or(false),
        ALIGN_CENTER_V => c
            .editor
            .align_many(&indices, AlignOp::CenterV)
            .unwrap_or(false),
        ALIGN_BOTTOM => c
            .editor
            .align_many(&indices, AlignOp::Bottom)
            .unwrap_or(false),
        DISTRIBUTE_H => c
            .editor
            .align_many(&indices, AlignOp::DistributeH)
            .unwrap_or(false),
        DISTRIBUTE_V => c
            .editor
            .align_many(&indices, AlignOp::DistributeV)
            .unwrap_or(false),
        GROUP_TOGGLE => toggle_group(c, &indices),
        _ => false,
    };
    if changed {
        let rev = c.editor.revision();
        c.selected = Some((indices[0], rev));
        c.multi_selection = Some((indices, rev));
    }
    changed
}

pub(in crate::desktop) fn group_shortcut(c: &mut Canvas, ungroup: bool) -> bool {
    c.cancel_gesture();
    let indices = c.selected_indices();
    if indices.is_empty() {
        return false;
    }
    let changed = if ungroup {
        c.editor.ungroup_many(&indices).unwrap_or(false)
    } else if indices.len() >= 2 {
        c.editor.group_many(&indices).ok().flatten().is_some()
    } else {
        false
    };
    if changed {
        let rev = c.editor.revision();
        c.selected = Some((indices[0], rev));
        c.multi_selection = (indices.len() > 1).then_some((indices, rev));
    }
    changed
}

fn toggle_group(c: &mut Canvas, indices: &[usize]) -> bool {
    if c.editor.selection_is_grouped(indices) {
        c.editor.ungroup_many(indices).unwrap_or(false)
    } else {
        c.editor.group_many(indices).ok().flatten().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        editor::Tool,
        viewport::{Point, Viewport},
    };

    fn multi_canvas() -> Canvas {
        let mut c = Canvas::new(Some(crate::desktop::image::Image {
            width: 200,
            height: 100,
            pixels: vec![255; 200 * 100 * 4].into(),
        }))
        .unwrap();
        c.viewport = Viewport {
            origin: Point::default(),
            scale: 1.0,
        };
        for &(x0, y0, x1, y1) in &[
            (10.0, 10.0, 30.0, 30.0),
            (50.0, 20.0, 70.0, 40.0),
            (130.0, 5.0, 150.0, 25.0),
        ] {
            c.editor
                .begin(Tool::Rectangle, Point { x: x0, y: y0 })
                .unwrap();
            c.editor.extend(Point { x: x1, y: y1 }).unwrap();
            assert!(c.editor.commit());
        }
        c.select_tool(Tool::Select);
        let rev = c.editor.revision();
        c.selected = Some((0, rev));
        c.multi_selection = Some((vec![0, 1, 2], rev));
        c
    }

    #[test]
    fn multi_select_bar_exposes_align_distribute_and_group_and_keeps_selection() {
        let mut c = multi_canvas();
        let list = fields(&c);
        assert_eq!(list.len(), 9);
        for f in &list {
            f.icon.as_ref().unwrap().validate().unwrap();
        }
        assert!(execute(&mut c, ALIGN_TOP));
        assert_eq!(c.selected_indices(), vec![0, 1, 2]);
        assert!((c.editor.elements()[0].points[0].y - 5.0).abs() < 0.01);
        assert!(execute(&mut c, GROUP_TOGGLE));
        assert!(c.editor.selection_is_grouped(&[0, 1, 2]));
        assert!(execute(&mut c, GROUP_TOGGLE));
        assert!(!c.editor.selection_is_grouped(&[0, 1, 2]));
    }
}
