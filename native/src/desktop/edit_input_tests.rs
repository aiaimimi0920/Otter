//! Verify host mapping with real Canvas state and in-memory image fixtures, without user-data reads.
use super::{canvas::Canvas, image::Image};
use crate::{editor::Tool, viewport::Point};

fn canvas() -> Canvas {
    Canvas::new(Some(Image {
        width: 100,
        height: 80,
        pixels: vec![255; 100 * 80 * 4].into(),
    }))
    .unwrap()
}
fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}

#[test]
fn mosaic_serial_and_persistent_shape_profiles_commit_and_restore_styles() {
    let mut c = canvas();
    assert_eq!(
        super::tool_commands::tool_for_command(0x4D),
        Some(Tool::Mosaic)
    );
    c.select_tool(Tool::Brush);
    c.editor
        .set_style(c.editor.style().with_width(7.0).unwrap());
    c.select_tool(Tool::Mosaic);
    assert_eq!(c.editor.style().width(), 28.0);
    c.editor
        .set_style(c.editor.style().with_mosaic_cell(24).unwrap());
    assert!(c.pointer_down(p(30.0, 30.0)));
    c.pointer_move(p(40.0, 35.0));
    c.pointer_move(p(50.0, 45.0));
    c.pointer_up(p(51.0, 45.0));
    assert_eq!(c.editor.elements().len(), 1);
    let stroke = c.editor.elements()[0].clone();
    assert_eq!(stroke.tool, Tool::Mosaic);
    assert_eq!(stroke.width, 28.0);
    assert_eq!(stroke.mosaic_cell, 24.0);
    assert_eq!(stroke.points.len(), 4);
    assert_eq!(stroke.points.last(), Some(&p(31.0, 25.0)));
    c.select_tool(Tool::Select);
    c.pointer_down(p(22.0, 30.0));
    assert_eq!(c.selected_index(), Some(0));
    c.cancel_gesture();
    c.select_tool(Tool::Mosaic);
    c.editor
        .set_style(c.editor.style().with_width(44.0).unwrap());
    c.select_tool(Tool::Brush);
    assert_eq!(c.editor.style().width(), 7.0);
    c.select_tool(Tool::Mosaic);
    assert_eq!(c.editor.style().width(), 44.0);
    assert_eq!(c.editor.style().mosaic_cell(), 24.0);
    c.pointer_down(p(35.0, 35.0));
    assert!(c.cancel_gesture());
    assert_eq!(c.editor.elements().len(), 1);
    assert!(c.editor.undo());
    assert!(c.editor.elements().is_empty());
    assert!(c.editor.redo());
    assert_eq!(c.editor.elements()[0].points, stroke.points);
    c.pointer_down(p(45.0, 45.0));
    c.pointer_up(p(45.0, 45.0));
    assert_eq!(c.editor.elements()[1].points.len(), 1);
    assert_eq!(c.editor.elements()[1].width, 44.0);

    let mut c = canvas();
    c.select_tool(Tool::Serial);
    c.tool_profiles.set_serial_radius(30);
    c.tool_profiles.set_serial_font_family("Segoe UI");
    let style = c
        .editor
        .style()
        .with_color(crate::stroke_style::Color(1, 2, 3))
        .with_fill(None);
    c.editor.set_style(style);
    c.pointer_down(p(60.0, 60.0));
    c.pointer_up(p(60.0, 60.0));
    let serial = &c.editor.elements()[0];
    assert_eq!(serial.points, vec![p(10.0, 10.0), p(70.0, 70.0)]);
    assert_eq!(serial.fill, None);
    assert_eq!(serial.color, crate::stroke_style::Color(1, 2, 3));
    assert_eq!(serial.text.as_ref().unwrap().font_size(), 35.0);
    assert_eq!(serial.text.as_ref().unwrap().family(), "Segoe UI");
    let revision = c.editor.revision();
    c.tool_profiles.set_serial_font_family("微软雅黑");
    assert_eq!(c.editor.revision(), revision);
    assert_eq!(
        c.editor.elements()[0].text.as_ref().unwrap().family(),
        "Segoe UI"
    );
    c.select_tool(Tool::Brush);
    c.select_tool(Tool::Serial);
    assert_eq!(c.editor.style(), style);
    assert_eq!(c.editor.elements().len(), 1);

    let mut c = canvas();
    c.select_tool(Tool::Serial);
    c.pointer_down(p(50.0, 50.0));
    c.pointer_up(p(50.0, 50.0));
    assert_eq!(c.editor.elements().len(), 1);
    assert_eq!(c.editor.elements()[0].text.as_ref().unwrap().content(), "1");
    c.editor.undo();
    c.pointer_down(p(60.0, 60.0));
    c.pointer_up(p(60.0, 60.0));
    assert_eq!(c.editor.elements()[0].text.as_ref().unwrap().content(), "1");

    let mut c = canvas();
    c.tool_profiles.shapes.lock_aspect = true;
    c.tool_profiles.shapes.cycle_ratio();
    c.tool_profiles.shapes.cycle_step();
    c.select_tool(Tool::Rectangle);
    assert!(!c.editor.has_edit_state());
    c.pointer_down(p(30.0, 30.0));
    c.pointer_move(p(70.0, 40.0));
    assert_eq!(c.editor.draft().unwrap().points[1], p(50.0, 40.0));
    c.refresh_constraints(true, false);
    assert_eq!(c.editor.draft().unwrap().points[1], p(50.0, 50.0));
    c.pointer_up(p(70.0, 40.0));
    assert_eq!(c.editor.elements()[0].points[1], p(50.0, 40.0));
    c.select_tool(Tool::Brush);
    c.select_tool(Tool::Ellipse);
    assert!(c.tool_profiles.shapes.lock_aspect);
    assert_eq!(c.tool_profiles.shapes.ratio_label(), "4:3");
    assert!(c.editor.undo());
    assert!(!c.editor.undo());
    assert!(c.editor.redo());
    assert_eq!(c.editor.elements()[0].points[1], p(50.0, 40.0));
}

#[test]
fn paintbrush_smoothing_and_linear_or_freehand_modifiers_apply_accurately() {
    let mut c = canvas();
    c.select_tool(Tool::Paintbrush);
    c.pointer_down_at(p(30.0, 30.0), 100.0);
    c.pointer_move_at(p(60.0, 50.0), false, false, 110.0);
    let weight = c.editor.draft().unwrap().brush_weights[1];
    let expected = crate::brush_dynamics::sample(
        p(40.0, 30.0),
        110.0,
        Some(crate::brush_dynamics::sample(p(10.0, 10.0), 100.0, None)),
    )
    .weight;
    assert_eq!(weight, expected);
    c.refresh_constraints(true, false);
    assert_eq!(c.last_pointer_time, 110.0);
    assert_eq!(c.editor.draft().unwrap().brush_weights[1], weight);
    c.pointer_up_at(p(70.0, 55.0), false, false, 120.0);
    assert_eq!(c.editor.elements()[0].brush_weights.len(), 3);

    let mut c = canvas();
    for _ in 0..4 {
        c.tool_profiles.cycle_brush_smoothing();
    }
    c.select_tool(Tool::Brush);
    c.pointer_down(p(20.0, 20.0));
    c.pointer_move(p(30.0, 30.0));
    c.pointer_up(p(40.0, 20.0));
    assert_eq!(c.editor.elements()[0].points[1], p(10.0, 1.25));
    c.select_tool(Tool::Line);
    c.select_tool(Tool::Brush);
    assert_eq!(c.tool_profiles.brush_smoothing(), 100);
    c.tool_profiles.cycle_brush_smoothing();
    assert_eq!(c.tool_profiles.brush_smoothing(), 0);
    assert_eq!(c.editor.elements()[0].points[1], p(10.0, 1.25));

    for tool in [Tool::Line, Tool::Arrow] {
        let mut c = canvas();
        c.viewport.scale = 2.0;
        c.select_tool(tool);
        c.pointer_down(p(40.0, 60.0));
        c.pointer_move_modified(p(100.0, 100.0), true, true);
        assert_eq!(c.editor.draft().unwrap().points[1], p(40.0, 50.0));
        assert!(c.editor.elements().is_empty());
        c.pointer_up_modified(p(110.0, 110.0), false, true);
        assert_eq!(
            c.editor.elements()[0].points,
            vec![p(10.0, 20.0), p(50.0, 50.0)]
        );
        assert!(c.editor.undo());
        assert!(c.editor.elements().is_empty());
        assert!(!c.editor.undo());
        assert!(c.editor.redo());
    }

    let mut c = canvas();
    c.select_tool(Tool::Brush);
    c.pointer_down(p(30.0, 30.0));
    c.pointer_move_modified(p(47.0, 43.0), false, true);
    assert_eq!(c.editor.draft().unwrap().points[1], p(27.0, 23.0));
    c.cancel_gesture();
    c.pointer_up_modified(p(60.0, 60.0), true, true);
    assert!(c.editor.elements().is_empty());
    assert!(!c.editor.undo());

    for tool in [Tool::Brush, Tool::Highlighter] {
        let mut c = canvas();
        c.select_tool(tool);
        c.pointer_down(p(30.0, 30.0));
        c.pointer_move(p(40.0, 50.0));
        c.pointer_move(p(60.0, 50.0));
        assert_eq!(c.editor.draft().unwrap().points.len(), 3);
        assert!(c.refresh_constraints(true, true));
        let points = &c.editor.draft().unwrap().points;
        assert_eq!(points.len(), 2);
        assert!(((points[1].x - 10.0) - (points[1].y - 10.0)).abs() < 0.001);
        assert!((points[1].x - 35.495).abs() < 0.001);
        assert!(!c.refresh_constraints(false, false));
        c.pointer_up_modified(p(70.0, 55.0), false, false);
        assert_eq!(c.editor.elements()[0].points.len(), 3);
        assert_eq!(c.editor.elements()[0].points[2], p(50.0, 35.0));
        assert!(c.editor.undo());
        assert!(!c.editor.undo());
    }
}

#[test]
fn shape_modifiers_live_constraint_refresh_and_angle_snap_preserve_history() {
    for tool in [
        Tool::Rectangle,
        Tool::RoundedRectangle,
        Tool::Ellipse,
        Tool::Triangle,
        Tool::Polygon,
    ] {
        let mut c = canvas();
        c.viewport.scale = 2.0;
        c.select_tool(tool);
        c.pointer_down(p(180.0, 100.0));
        c.pointer_move_modified(p(280.0, 160.0), true, true);
        assert_eq!(c.editor.draft().unwrap().points[1], p(100.0, 60.0));
        c.pointer_up_modified(p(210.0, 170.0), false, true);
        assert_eq!(c.editor.elements()[0].points[1], p(100.0, 80.0));
        assert!(c.editor.undo());
        assert!(c.editor.elements().is_empty());
        assert!(!c.editor.undo());
        assert!(c.editor.redo());
    }

    let mut c = canvas();
    c.select_tool(Tool::Rectangle);
    c.pointer_down(p(40.0, 40.0));
    c.pointer_up_modified(p(43.0, 44.0), true, true);
    assert!(c.editor.elements().is_empty());
    assert!(!c.editor.undo());

    let mut c = canvas();
    c.select_tool(Tool::Rectangle);
    c.pointer_down(p(30.0, 30.0));
    c.pointer_move(p(57.0, 43.0));
    let revision = c.editor.revision();
    assert!(c.refresh_constraints(true, false));
    assert_eq!(c.editor.draft().unwrap().points[1], p(37.0, 37.0));
    assert!(!c.refresh_constraints(true, false));
    assert!(c.refresh_constraints(true, true));
    assert_eq!(c.editor.draft().unwrap().points[1], p(40.0, 40.0));
    assert!(c.refresh_constraints(false, false));
    assert_eq!(c.editor.draft().unwrap().points[1], p(37.0, 23.0));
    assert_eq!(c.editor.revision(), revision);
    assert!(c.editor.elements().is_empty());
    c.cancel_gesture();
    assert!(c.draft_pointer.is_none());
    assert!(!c.refresh_constraints(true, true));

    let mut c = canvas();
    c.select_tool(Tool::Brush);
    c.pointer_down(p(30.0, 30.0));
    assert!(!c.refresh_constraints(true, true));
    assert_eq!(c.editor.draft().unwrap().points.len(), 1);
    c.pointer_up(p(40.0, 40.0));
    assert!(c.draft_pointer.is_none());
    assert!(!c.refresh_constraints(false, false));
    assert!(c.editor.draft().is_none());
    assert_eq!(c.editor.elements().len(), 1);

    let mut c = canvas();
    c.tool_profiles.toggle_angle_snap(Tool::Line);
    c.select_tool(Tool::Line);
    c.pointer_down(p(30.0, 30.0));
    c.pointer_up(p(70.0, 42.0));
    let stroke = &c.editor.elements()[0];
    let dx = stroke.points[1].x - stroke.points[0].x;
    let dy = stroke.points[1].y - stroke.points[0].y;
    assert!((dy.atan2(dx).to_degrees() - 15.0).abs() < 0.001);
    c.select_tool(Tool::Arrow);
    c.pointer_down(p(30.0, 30.0));
    c.pointer_up(p(70.0, 42.0));
    assert_eq!(c.editor.elements()[1].points[1], p(50.0, 22.0));
    c.select_tool(Tool::Line);
    assert!(c.tool_profiles.angle_snap(Tool::Line));
    assert_eq!(c.editor.elements().len(), 2);
}

#[test]
fn viewport_coordinates_cancellation_pan_replacement_and_tool_profiles() {
    use crate::stroke_style::{Color, StrokeStyle};

    let mut c = canvas();
    c.viewport.scale = 2.0;
    c.select_tool(Tool::Brush);
    assert!(c.pointer_down(p(40.0, 60.0)));
    c.pointer_move(p(60.0, 60.0));
    assert!(c.editor.elements().is_empty());
    assert!(c.pointer_up(p(80.0, 100.0)));
    assert_eq!(
        c.editor.elements()[0].points,
        vec![p(10.0, 20.0), p(20.0, 20.0), p(30.0, 40.0)]
    );
    assert!(c.editor.undo());
    assert!(c.editor.elements().is_empty());
    assert!(c.editor.redo());

    let mut c = canvas();
    c.select_tool(Tool::Brush);
    assert!(!c.pointer_down(p(0.0, 0.0)));
    c.pointer_up(p(30.0, 30.0));
    assert!(c.editor.elements().is_empty());
    c.pointer_down(p(30.0, 30.0));
    c.pointer_move(p(50.0, 50.0));
    assert!(c.cancel_gesture());
    c.pointer_up(p(60.0, 60.0));
    assert!(c.editor.elements().is_empty());

    let mut c = canvas();
    c.select_tool(Tool::Brush);
    c.pointer_down(p(30.0, 30.0));
    assert!(c.select_tool(Tool::Pan));
    c.pointer_down(p(30.0, 30.0));
    c.pointer_up(p(40.0, 50.0));
    assert_eq!(c.viewport.origin, p(30.0, 40.0));
    assert!(!c.editor.undo());
    assert!(c.editor.elements().is_empty());

    let mut c = canvas();
    c.select_tool(Tool::Brush);
    let style = StrokeStyle::new(9.0, Color(12, 34, 56)).unwrap();
    c.editor.set_style(style);
    c.pointer_down(p(30.0, 30.0));
    c.pointer_up(p(40.0, 40.0));
    let snapshot = c.editor.export_snapshot();
    let source = c.image.as_ref().unwrap().clone();
    let weak = source.pixels.downgrade();
    c.replace_image(Image {
        width: 16,
        height: 8,
        pixels: vec![0; 16 * 8 * 4].into(),
    })
    .unwrap();
    assert_eq!(c.image.as_ref().unwrap().width, 16);
    assert!(!c.editor.has_edit_state());
    assert!(!c.editor.undo());
    assert!(!c.editor.redo());
    assert_eq!(c.editor.style(), style);
    assert_eq!(c.tool, Tool::Brush);
    assert_eq!(snapshot.elements().len(), 1);
    assert!(weak.upgrade().is_some());
    drop(source);
    assert!(weak.upgrade().is_some());
    drop(snapshot);
    assert!(weak.upgrade().is_none());

    let mut c = canvas();
    c.select_tool(Tool::Brush);
    c.editor
        .set_style(c.editor.style().with_width(20.0).unwrap());
    c.pointer_down(p(30.0, 30.0));
    c.pointer_up(p(40.0, 40.0));
    let revision = c.editor.revision();
    c.select_tool(Tool::Rectangle);
    assert_eq!(c.editor.style().width(), 3.0);
    c.editor
        .set_style(c.editor.style().with_width(6.0).unwrap());
    c.select_tool(Tool::Brush);
    assert_eq!(c.editor.style().width(), 20.0);
    assert_eq!(c.editor.revision(), revision);
    assert_eq!(c.editor.elements()[0].width, 20.0);
    c.editor.undo();
    c.select_tool(Tool::Rectangle);
    assert_eq!(c.editor.style().width(), 6.0);
    assert!(c.editor.redo());
}
