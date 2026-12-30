//! A selection projects the committed annotation, never the next gesture's saved controls.
use super::*;
use crate::{
    blur_image::BlurImage,
    desktop::image::Image,
    stroke_style::{DashPattern, PaintAlpha},
    viewport::Point,
};
use neuro_mini_ui::{ColorAction, Rgba};
use otter_runtime::tool_profiles::SavedToolProfiles;

fn canvas() -> Canvas {
    let mut c = Canvas::new(Some(Image {
        width: 64,
        height: 64,
        pixels: vec![255; 64 * 64 * 4].into(),
    }))
    .unwrap();
    c.pinned = true;
    c.viewport.origin = Point::default();
    c
}

fn defaults(c: &Canvas) -> (StrokeStyle, SavedToolProfiles) {
    (
        c.editor.style(),
        SavedToolProfiles::capture(
            &c.tool_profiles,
            c.erase_annotations_only,
            c.editor.spotlight_percent(),
        ),
    )
}

fn selected(tool: Tool, rect: bool, solid: bool) -> Canvas {
    let mut c = canvas();
    c.editor.set_style(
        StrokeStyle::new(13., Color(1, 2, 3))
            .unwrap()
            .with_fill(Some(Color(4, 5, 6)))
            .with_paint_alpha(PaintAlpha::new(0.25, 0.75).unwrap())
            .with_dash(DashPattern::Dash)
            .with_sides(7)
            .with_opacity(0.6)
            .unwrap()
            .with_mosaic_cell(14)
            .unwrap()
            .with_solid_mask(solid.then_some(Color(7, 8, 9))),
    );
    let start = Point { x: 4., y: 4. };
    if tool == Tool::Blur {
        let image = BlurImage::with_strength(64, 64, vec![128; 64 * 64 * 4].into(), 17.).unwrap();
        assert!(c.editor.begin_blur(start, image).unwrap());
    } else {
        assert!(c.editor.begin(tool, start).unwrap());
    }
    if rect {
        c.editor.mark_effect_rect().unwrap();
    }
    c.editor.extend(Point { x: 48., y: 48. }).unwrap();
    assert!(c.editor.commit());
    c.select_tool(Tool::Select);
    c.editor.set_style(StrokeStyle::default());
    c.selected = Some((0, c.editor.revision()));
    c
}

fn ids(c: &Canvas) -> Vec<u16> {
    fields(c).iter().map(|f| f.id).collect()
}
fn kind(c: &Canvas, id: u16) -> Kind {
    fields(c).into_iter().find(|f| f.id == id).unwrap().kind
}
fn edit(c: &mut Canvas, id: u16, raw: &str) {
    assert!(ids(c).contains(&id), "missing field {id}");
    unsafe { apply::value(c, id, Some(raw)) }.unwrap();
    assert_eq!(c.selected_index(), Some(0));
}

#[test]
fn selected_shape_styles_round_trip_without_gesture_defaults() {
    for tool in [
        Tool::Rectangle,
        Tool::RoundedRectangle,
        Tool::Ellipse,
        Tool::Triangle,
        Tool::Polygon,
    ] {
        let mut c = selected(tool, false, false);
        let original = defaults(&c);
        let fields = ids(&c);
        assert_eq!(fields.contains(&RADIUS), tool != Tool::Ellipse, "{tool:?}");
        assert_eq!(fields.contains(&SIDES), tool == Tool::Polygon, "{tool:?}");
        assert!(
            !fields
                .iter()
                .any(|id| matches!(*id, RATIO | CONSTRAIN | STEP)),
            "{tool:?}"
        );
        assert!(matches!(
            kind(&c, FILL),
            Kind::Color {
                rgb: Some(0x040506),
                ..
            }
        ));
        assert!(matches!(
            kind(&c, STROKE),
            Kind::Color {
                rgb: Some(0x010203),
                ..
            }
        ));
        assert!(matches!(
            kind(&c, WIDTH),
            Kind::Number {
                value: 13,
                min: 0,
                ..
            }
        ));
        assert!(matches!(kind(&c, OPACITY), Kind::Number { value: 60, .. }));
        apply::rgba(
            &mut c,
            true,
            Rgba {
                r: 8,
                g: 12,
                b: 20,
                a: 128,
            },
        );
        assert_eq!(c.editor.elements()[0].paint_alpha.stroke(), 0.25);
        apply::color(&mut c, false, Some(Color(20, 30, 40)));
        edit(&mut c, WIDTH, "0");
        edit(&mut c, OPACITY, "72");
        if tool != Tool::Ellipse {
            edit(&mut c, RADIUS, "12");
            assert_eq!(c.editor.elements()[0].corner_radius, 12.);
        }
        if tool == Tool::Polygon {
            assert!(matches!(kind(&c, SIDES), Kind::Number { value: 7, .. }));
            edit(&mut c, SIDES, "11");
            assert_eq!(c.editor.elements()[0].sides, 11);
        }
        edit(&mut c, DASH, "2");
        let stroke = &c.editor.elements()[0];
        assert_eq!(stroke.fill, Some(Color(8, 12, 20)));
        assert_eq!(stroke.paint_alpha.fill(), 128. / 255.);
        assert_eq!(stroke.color, Color(20, 30, 40));
        assert_eq!(stroke.width, 0.);
        assert_eq!(stroke.opacity, 0.72);
        assert_eq!(stroke.dash, DashPattern::DashDot);
        assert_eq!(defaults(&c), original, "{tool:?}");
        assert!(c.editor.undo());
        assert_eq!(c.editor.elements()[0].dash, DashPattern::Dash);
        assert_eq!(c.editor.elements()[0].width, 0.);
        assert!(view(&c).is_none(), "stale selection, {tool:?}");
        assert!(c.editor.redo());
        assert_eq!(c.editor.elements()[0].dash, DashPattern::DashDot);
    }
}

#[test]
fn selected_blur_strength_targets_the_current_annotation_not_creation() {
    for rect in [false, true] {
        let mut c = selected(Tool::Blur, rect, false);
        let original = defaults(&c);
        assert_eq!(ids(&c).contains(&WIDTH), !rect);
        assert!(!ids(&c).contains(&EFFECT_RECT));
        assert!(matches!(
            kind(&c, STRENGTH),
            Kind::Number {
                value: 17,
                min: 1,
                max: 64,
                ..
            }
        ));
        let request = apply::selected_blur_request(&c, None, Some("1"))
            .unwrap()
            .unwrap();
        assert_eq!(request.target, Some(0));
        assert_eq!(request.sigma, 1.);
        assert_eq!(request.revision, c.editor.revision());
        assert!(apply::selected_blur_request(&c, Some(&request), Some("1"))
            .unwrap()
            .is_none());
        assert!(apply::selected_blur_request(&c, Some(&request), Some("65")).is_err());
        assert!(unsafe { apply::value(&mut c, STRENGTH, Some("12")) }.is_err());
        assert_eq!(
            c.editor.elements()[0].blur.as_ref().unwrap().strength(),
            17.
        );
        assert_eq!(defaults(&c), original);
    }
}

#[test]
fn rectangle_radius_changes_drawn_geometry_and_undo_restores_it() {
    let mut c = canvas();
    c.select_tool(Tool::Rectangle);
    unsafe { apply::value(&mut c, RADIUS, Some("9")) }.unwrap();
    assert!(c.pointer_down(Point { x: 8., y: 8. }));
    assert!(c.pointer_up(Point { x: 48., y: 48. }));
    assert_eq!(c.editor.elements()[0].tool, Tool::RoundedRectangle);
    c.select_tool(Tool::Select);
    c.selected = Some((0, c.editor.revision()));
    let id = c.editor.elements()[0].annotation_id().to_owned();
    let original = defaults(&c);
    assert!(matches!(kind(&c, RADIUS), Kind::Number { value: 9, .. }));
    edit(&mut c, RADIUS, "0");
    assert_eq!(c.editor.elements()[0].tool, Tool::Rectangle);
    edit(&mut c, RADIUS, "12");
    assert_eq!(c.editor.elements()[0].tool, Tool::RoundedRectangle);
    assert_eq!(c.editor.elements()[0].annotation_id(), id);
    assert!(c.editor.undo());
    assert_eq!(c.editor.elements()[0].tool, Tool::Rectangle);
    assert_eq!(c.editor.elements()[0].corner_radius, 0.);
    assert!(c.editor.redo());
    assert_eq!(c.editor.elements()[0].tool, Tool::RoundedRectangle);
    assert_eq!(c.editor.elements()[0].corner_radius, 12.);
    assert_eq!(defaults(&c), original);
}

#[test]
fn selected_brush_paths_only_edit_live_paint_properties() {
    for tool in [
        Tool::Brush,
        Tool::Highlighter,
        Tool::Paintbrush,
        Tool::Polyline,
    ] {
        let mut c = selected(tool, false, false);
        let original = defaults(&c);
        let fields = ids(&c);
        assert!(!fields.contains(&SMOOTH), "{tool:?}");
        assert!(!fields.contains(&ARROW), "{tool:?}");
        assert_eq!(fields.contains(&DASH), tool == Tool::Brush, "{tool:?}");
        assert_eq!(
            fields.contains(&GLOW),
            matches!(tool, Tool::Brush | Tool::Highlighter),
            "{tool:?}"
        );
        assert!(matches!(
            kind(&c, STROKE),
            Kind::Color {
                rgb: Some(0x010203),
                ..
            }
        ));
        apply::color(&mut c, false, Some(Color(21, 22, 23)));
        edit(&mut c, WIDTH, "17");
        edit(&mut c, OPACITY, "25");
        assert_eq!(c.editor.elements()[0].color, Color(21, 22, 23));
        assert_eq!(c.editor.elements()[0].width, 17.);
        assert_eq!(c.editor.elements()[0].opacity, 0.25);
        if fields.contains(&GLOW) {
            let lit = tool == Tool::Highlighter;
            assert!(matches!(kind(&c, GLOW), Kind::Action {active, ..} if active == lit));
            edit(&mut c, GLOW, "");
            assert!(matches!(kind(&c, GLOW), Kind::Action {active, ..} if active != lit));
            assert_eq!(c.editor.elements()[0].tool == Tool::Highlighter, !lit);
            assert!(c.editor.undo());
            assert_eq!(c.editor.elements()[0].tool, tool);
        }
        assert_eq!(defaults(&c), original, "{tool:?}");
    }
}

#[test]
fn selected_mosaic_and_solid_keep_their_geometry_and_use_distinct_parameters() {
    for (rect, solid) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut c = selected(Tool::Mosaic, rect, solid);
        let original = defaults(&c);
        let points = c.editor.elements()[0].points.clone();
        let fields = ids(&c);
        assert!(!fields.contains(&EFFECT_RECT));
        assert_eq!(fields.contains(&WIDTH), !rect);
        assert_eq!(fields.contains(&SOLID_COLOR), solid);
        assert_eq!(fields.contains(&CELL), !solid);
        assert_eq!(fields.contains(&MOSAIC_MODE), !solid);
        if rect {
            assert!(unsafe { apply::value(&mut c, WIDTH, Some("37")) }.is_err());
        } else {
            assert!(matches!(
                kind(&c, WIDTH),
                Kind::Number {
                    value: 13,
                    min: 4,
                    max: 200,
                    ..
                }
            ));
            edit(&mut c, WIDTH, "37");
        }
        if solid {
            assert!(matches!(
                kind(&c, SOLID_COLOR),
                Kind::Color {
                    rgb: Some(0x070809),
                    ..
                }
            ));
            color_picker::apply_mask(&mut c, ColorAction::Apply(Rgba::rgb(101, 102, 103)));
            assert_eq!(
                c.editor.elements()[0].solid_mask,
                Some(Color(101, 102, 103))
            );
        } else {
            assert!(matches!(kind(&c, CELL), Kind::Number { value: 14, .. }));
            edit(&mut c, CELL, "32");
            assert_eq!(c.editor.elements()[0].mosaic_cell, 32.);
        }
        assert_eq!(c.selected_index(), Some(0));
        assert_eq!(c.editor.elements()[0].points, points);
        assert_eq!(c.editor.elements()[0].effect_rect, rect);
        assert!(c.editor.undo());
        let old = &c.editor.elements()[0];
        assert_eq!(old.width, if rect { 13. } else { 37. });
        assert_eq!(old.solid_mask, solid.then_some(Color(7, 8, 9)));
        assert_eq!(old.mosaic_cell, 14.);
        assert_eq!(defaults(&c), original);
    }
}

#[test]
fn mosaic_mode_toggle_remembers_creation_but_undo_only_changes_selection() {
    use crate::stroke_style::MosaicMode::*;
    let mut c = canvas();
    c.select_tool(Tool::Mosaic);
    assert_eq!(c.editor.style().mosaic_mode(), Pixelate);
    assert!(matches!(
        kind(&c, MOSAIC_MODE),
        Kind::Action { active: false, .. }
    ));
    unsafe { apply::value(&mut c, MOSAIC_MODE, None) }.unwrap();
    c.select_tool(Tool::Brush);
    c.select_tool(Tool::Mosaic);
    assert_eq!(c.editor.style().mosaic_mode(), PrivacyGrid);
    assert!(matches!(
        kind(&c, MOSAIC_MODE),
        Kind::Action { active: true, .. }
    ));
    for rect in [false, true] {
        let mut c = selected(Tool::Mosaic, rect, false);
        let before = defaults(&c);
        edit(&mut c, MOSAIC_MODE, "");
        assert_eq!(c.editor.elements()[0].mosaic_mode, PrivacyGrid);
        assert_eq!(defaults(&c), before);
        assert!(c.editor.undo());
        assert_eq!(c.editor.elements()[0].mosaic_mode, Pixelate);
        assert!(c.editor.redo());
        assert_eq!(c.editor.elements()[0].mosaic_mode, PrivacyGrid);
    }
}

#[test]
fn selected_lens_and_spotlight_shape_do_not_replace_creation_defaults() {
    for tool in [Tool::Magnifier, Tool::SpotRect] {
        let mut c = selected(tool, false, false);
        let original = defaults(&c);
        edit(&mut c, SHAPE, "1");
        if tool == Tool::Magnifier {
            edit(&mut c, LENS_ZOOM, "400");
            let lens = c.editor.elements()[0].lens.unwrap();
            assert_eq!(lens.shape, crate::editor::LensShape::Rounded);
            assert_eq!(lens.percent, 400);
        } else {
            assert_eq!(c.editor.elements()[0].tool, Tool::SpotRounded);
        }
        assert!(ids(&c).contains(&RADIUS));
        assert_eq!(defaults(&c), original, "{tool:?}");
    }
}

#[test]
fn multiple_selection_keeps_alignment_and_never_redirects_to_the_first_item() {
    let mut c = selected(Tool::Rectangle, false, false);
    c.editor.duplicate(0).unwrap();
    let rev = c.editor.revision();
    c.selected = Some((0, rev));
    c.multi_selection = Some((vec![0, 1], rev));
    assert!(view(&c).is_none());
    let fields = ids(&c);
    assert!(fields.contains(&multi::ALIGN_LEFT));
    assert!(fields.into_iter().all(multi::handles));
    unsafe { apply::value(&mut c, WIDTH, Some("17")) }.unwrap();
    assert_eq!(c.editor.revision(), rev);
    assert!(c.editor.elements().iter().all(|s| s.width == 13.));
}
