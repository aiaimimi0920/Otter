//! Otter owns command glyphs. Neuro-mini paints them in the current control state.
use crate::{desktop::canvas::Canvas, editor::Tool};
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
        crate::desktop::tool_commands::AUTO_REDACT_SENSITIVE => svg!("AutoRedact"),
        crate::desktop::pixel_ruler_hud::TOGGLE => svg!("PixelRuler"),
        crate::desktop::tool_commands::SOLID_REDACT => svg!("SolidRedact"),
        crate::desktop::tool_commands::MAGIC_ERASER => svg!("MagicEraser"),
        crate::desktop::tool_commands::SIMPLIFY => svg!("Simplify"),
        crate::desktop::tool_commands::CALLOUT => svg!("PropertyCallout"),
        0x56 => svg!("MoveMode"),
        0x53 | 0x6101 => svg!("SelectMode"),
        0x52 => svg!("RectTool"),
        0x21f1 | 0x21f2 | 0x21f3 => svg!("Spotlight"),
        0x51 => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><rect x="5" y="6" width="14" height="12" rx="3.8" /></svg>"#,
        ),
        0x45 => svg!("EllipseTool"),
        0x21f4 => svg!("Magnifier"),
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

/// Snapshot before calling Win32: a synchronous paint can re-enter the host.
#[derive(Clone, Copy, Default)]
pub(in crate::desktop) struct LineFaces {
    straight: bool,
    curve: bool,
}

impl LineFaces {
    pub(in crate::desktop) fn read(canvas: &Canvas) -> Self {
        // Until a tool switch, the current creation style can be newer than its profile.
        let current = canvas.editor.style();
        let arrow = |tool| {
            if canvas.tool == tool {
                current.arrow()
            } else {
                canvas.tool_profiles.active_style_for(tool, current).arrow()
            }
        };
        Self {
            straight: arrow(Tool::Line),
            curve: arrow(Tool::Bezier),
        }
    }

    pub(in crate::desktop) fn icon(self, command: usize) -> Icon {
        match command {
            0x4c if self.straight => svg!("LineArrow"),
            0x4b if self.curve => svg!("BezierArrow"),
            _ => icon(command),
        }
    }
}
