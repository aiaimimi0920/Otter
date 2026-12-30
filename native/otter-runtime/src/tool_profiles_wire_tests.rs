use super::*;

#[test]
fn mosaic_mode_survives_profile_save_and_tool_switch() {
    let mut tools = ToolProfiles::default();
    let original = StrokeStyle::default();
    assert_eq!(original.mosaic_mode(), MosaicMode::Pixelate);
    tools.record_active(
        Tool::Mosaic,
        original.with_mosaic_mode(MosaicMode::PrivacyGrid),
    );
    let wire = serde_json::to_string(&SavedToolProfiles::capture(&tools, false, 50)).unwrap();
    assert!(wire.contains("privacy-grid"));
    let mut dst = ToolProfiles::default();
    serde_json::from_str::<SavedToolProfiles>(&wire)
        .unwrap()
        .apply_to(&mut dst)
        .unwrap();
    assert_eq!(
        dst.switch(Tool::Brush, Tool::Mosaic, original)
            .mosaic_mode(),
        MosaicMode::PrivacyGrid
    );
    assert!(
        serde_json::from_str::<SavedToolProfiles>(&wire.replace("privacy-grid", "bogus")).is_err()
    );
}

#[test]
fn magic_auto_refill_is_opt_in_and_survives_profile_restore() {
    let mut tools = ToolProfiles::default();
    assert!(!tools.magic_eraser.auto_refill);
    tools.magic_eraser.auto_refill = true;
    let mut wire = serde_json::to_value(SavedToolProfiles::capture(&tools, false, 50)).unwrap();
    let mut dst = ToolProfiles::default();
    let saved: SavedToolProfiles = serde_json::from_value(wire.clone()).unwrap();
    saved.apply_to(&mut dst).unwrap();
    assert!(dst.magic_eraser.auto_refill);
    wire.as_object_mut().unwrap().remove("magicAutoRefill");
    let legacy: SavedToolProfiles = serde_json::from_value(wire.clone()).unwrap();
    legacy.apply_to(&mut dst).unwrap();
    assert!(!dst.magic_eraser.auto_refill);
    wire["magicAutoRefill"] = "yes".into();
    assert!(serde_json::from_value::<SavedToolProfiles>(wire).is_err());
}

#[test]
fn saved_tool_profiles_roundtrip_blue_purple_rectangle_and_all_subtool_options() {
    let mut src = ToolProfiles::default();
    let rect = StrokeStyle::default()
        .with_color(Color(37, 99, 235))
        .with_fill(Some(Color(147, 51, 234)))
        .with_paint_alpha(PaintAlpha::new(0.85, 0.65).unwrap())
        .with_width(7.0)
        .unwrap()
        .with_corner_radius(18.0)
        .unwrap()
        .with_dash(DashPattern::Dash);
    src.record_active(Tool::Rectangle, rect);
    src.record_active(
        Tool::Polygon,
        StrokeStyle::default()
            .with_color(Color(16, 185, 129))
            .with_sides(8),
    );
    src.record_active(
        Tool::Brush,
        StrokeStyle::default()
            .with_color(Color(245, 158, 11))
            .with_width(11.0)
            .unwrap()
            .with_opacity(0.6)
            .unwrap(),
    );
    assert!(src.set_smoothing(Tool::Brush, 75));
    src.toggle_brush_highlighter();
    assert!(src.toggle_angle_snap(Tool::Line));
    assert!(src.shapes.set_ratio("16:9"));
    assert!(src.shapes.set_step("15"));
    src.shapes.lock_aspect = true;
    src.callout_style.fill = Some(Color(30, 41, 59));
    src.callout_style.leader_color = Color(56, 189, 248);
    src.curved_callout = true;
    src.review_mark = Some(Mark::Pass);
    assert!(src.set_serial_radius(24));
    assert!(src.set_blur_strength(22.0));
    src.effect_rect = true;
    src.spotlight_shape = Tool::SpotEllipse;
    src.lens.percent = 400;
    src.lens.shape = LensShape::Rounded;

    let wire = serde_json::to_vec(&SavedToolProfiles::capture(&src, true, 74)).unwrap();
    let decoded: SavedToolProfiles = serde_json::from_slice(&wire).unwrap();

    let mut dst = ToolProfiles::default();
    decoded.apply_to(&mut dst).unwrap();

    let restored_rect = dst.switch(Tool::Pan, Tool::Rectangle, StrokeStyle::default());
    assert_eq!(restored_rect.color(), Color(37, 99, 235));
    assert_eq!(restored_rect.fill(), Some(Color(147, 51, 234)));
    assert_eq!(restored_rect.width(), 7.0);
    assert_eq!(restored_rect.corner_radius(), 18.0);
    assert_eq!(restored_rect.dash(), DashPattern::Dash);
    assert!(dst.shapes.lock_aspect);
    assert_eq!(dst.shapes.ratio_label(), "16:9");
    assert_eq!(dst.shapes.step(), 15);

    let restored_poly = dst.switch(Tool::Rectangle, Tool::Polygon, restored_rect);
    assert_eq!(restored_poly.color(), Color(16, 185, 129));
    assert_eq!(restored_poly.sides(), 8);

    let restored_brush = dst.switch(Tool::Polygon, Tool::Brush, restored_poly);
    assert_eq!(restored_brush.color(), Color(245, 158, 11));
    assert_eq!(restored_brush.width(), 11.0);
    assert_eq!(restored_brush.opacity(), 0.6);
    assert_eq!(dst.smoothing(Tool::Brush), 75);
    assert!(dst.brush_highlighter_enabled());
    assert!(dst.angle_snap(Tool::Line));
    assert_eq!(dst.callout_style.fill, Some(Color(30, 41, 59)));
    assert_eq!(dst.callout_style.leader_color, Color(56, 189, 248));
    assert!(dst.curved_callout);
    assert_eq!(dst.review_mark, Some(Mark::Pass));
    assert_eq!(dst.serial_radius(), 24);
    assert_eq!(dst.blur_strength(), 22.0);
    assert!(dst.effect_rect);
    assert_eq!(dst.spotlight_shape, Tool::SpotEllipse);
    assert_eq!(dst.lens.percent, 400);
    assert_eq!(dst.lens.shape, LensShape::Rounded);
    assert!(decoded.erase_annotations_only);
    assert_eq!(decoded.spotlight_percent, 74);
}
