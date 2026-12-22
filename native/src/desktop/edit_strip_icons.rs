//! Command mapping for original baseline SVG assets; export-native-edit-icons.cjs exports graphic data unchanged.
use neuro_mini_ui::Icon;
macro_rules! svg {
    ($name:literal) => {
        Icon::svg(include_str!(concat!(
            "../../assets/edit-strip/",
            $name,
            ".svg"
        )))
    };
}
pub(in crate::desktop) fn icon(command: usize) -> Icon {
    match command {
        crate::desktop::tool_commands::AUTO_REDACT_SENSITIVE => Icon::svg(
            r#"<svg viewBox="0 0 24 24" stroke="currentColor" fill="none" stroke-width="1.8"><path d="M3 8V4h5m8 0h5v4M3 16v4h5m8 0h5v-4"/><rect x="5" y="10" width="14" height="4" fill="currentColor"/></svg>"#,
        ),
        crate::desktop::pixel_ruler_hud::TOGGLE => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M2.8 14.8 14.8 2.8 21.2 9.2 9.2 21.2ZM5.8 11.8 8.2 14.2M8.8 8.8 10.4 10.4M11.8 5.8 14.2 8.2"/></svg>"#,
        ),
        crate::desktop::tool_commands::SOLID_REDACT => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 5.5h16M4 18.5h16"/><rect x="3.5" y="8.5" width="17" height="7" rx="1.6" fill="currentColor" stroke="none"/></svg>"#,
        ),
        crate::desktop::tool_commands::MAGIC_ERASER => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m7 21-4.3-4.3a1 1 0 0 1 0-1.4l9.6-9.6a1 1 0 0 1 1.4 0l5.6 5.6a1 1 0 0 1 0 1.4L13 19"/><path d="M18 3l.8 2.2L21 6l-2.2.8L18 9l-.8-2.2L15 6l2.2-.8zM5 13l5 5M7 21h14"/></svg>"#,
        ),
        crate::desktop::tool_commands::SIMPLIFY => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.5"/><rect x="6.5" y="8" width="5" height="5" rx="2.5" fill="currentColor" stroke="none"/><rect x="13" y="8.5" width="4.5" height="2" rx="1" fill="currentColor" stroke="none"/><rect x="13" y="12" width="3.5" height="2" rx="1" fill="currentColor" stroke="none"/><rect x="6.5" y="15.2" width="11" height="2" rx="1" fill="currentColor" stroke="none"/></svg>"#,
        ),
        crate::desktop::tool_commands::CALLOUT => svg!("PropertyCallout"),
        0x56 => svg!("MoveMode"),
        0x53 | 0x6101 => svg!("SelectMode"),
        0x52 => svg!("RectTool"),
        0x21f1 | 0x21f2 | 0x21f3 => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="5" width="16" height="14" rx="2" stroke-dasharray="2.5 2.5" /><rect x="7.5" y="8" width="9" height="8" /></svg>"#,
        ),
        0x51 => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="5" y="6" width="14" height="12" rx="3.8" /></svg>"#,
        ),
        0x45 => svg!("EllipseTool"),
        0x21f4 => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><circle cx="10.5" cy="10.5" r="6" /><path d="M15 15L20 20M8 10.5H13M10.5 8V13" /></svg>"#,
        ),
        0x54 => svg!("TriangleTool"),
        0x50 => svg!("PolygonTool"),
        0x4c | 0x41 | 0x55 => svg!("LineTool"),
        0x4b => svg!("BezierTool"),
        0x42 | 0x48 => svg!("BrushTool"),
        0x4a => svg!("Paintbrush"),
        0x58 => svg!("TextTool"),
        0x4e => svg!("SerialTool"),
        0x4d => svg!("MosaicTool"),
        0x47 => svg!("BlurTool"),
        0x57 => svg!("EraserTool"),
        0x102e => svg!("CropTool"),
        crate::desktop::crop_input::STRIP_CUT => {
            crate::desktop::edit_properties::crop::icons::mode_icon(
                crate::desktop::edit_properties::crop::Mode::StripCut,
            )
        }
        crate::desktop::crop_input::STRIP_INSERT => {
            crate::desktop::edit_properties::crop::icons::mode_icon(
                crate::desktop::edit_properties::crop::Mode::StripInsert,
            )
        }
        0x1007 => svg!("UndoTool"),
        0x1008 => svg!("RedoTool"),
        0x1022 => svg!("RasterizeSelectedTool"),
        0x1023 => svg!("RasterizeAllTool"),
        0x6108 => svg!("Ocr"),
        0x6109 => svg!("Translate"),
        0x610a => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="2" y="3" width="20" height="18" rx="2"/><rect x="6" y="7" width="12" height="10" rx="1"/></svg>"#,
        ),
        _ => svg!("Settings"),
    }
}
