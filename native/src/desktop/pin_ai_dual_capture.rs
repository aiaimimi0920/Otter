//! Capture only committed visible geometry on the owner thread. Never send
//! local paths, private stroke identities, or hidden text as planner metadata.
use crate::{
    ai_flow_scene::{
        ControlCategory, SceneControlSpec, SceneManifest, TranslationBlockSpec, TranslationManifest,
    },
    desktop::{
        pin_ai_spatial::model::{sanitize_wire_prompt, AiTarget},
        translation_overrides::Mode,
        State,
    },
    editor::{is_privacy_redaction, Editor, Stroke, Tool},
    viewport::Point,
};
use otter_core::translation_block_layout::MAX_BLOCKS;

#[derive(Clone, Copy)]
pub(super) struct Frame(pub [f32; 4]);
impl Frame {
    fn size(self) -> (u32, u32) {
        (
            self.0[2].round().max(1.) as u32,
            self.0[3].round().max(1.) as u32,
        )
    }
    fn map(self, x: f32, y: f32) -> [f32; 2] {
        let [ox, oy, w, h] = self.0;
        let size = self.size();
        [(x - ox) * size.0 as f32 / w, (y - oy) * size.1 as f32 / h]
    }
    fn rect(self, low: [f32; 2], high: [f32; 2]) -> Option<[u32; 4]> {
        let [x, y] = self.map(low[0], low[1]).map(|v| v.floor().max(0.) as u32);
        let [r, b] = self.map(high[0], high[1]).map(|v| v.ceil().max(0.) as u32);
        let (w, h) = self.size();
        let width = r.min(w).saturating_sub(x);
        let height = b.min(h).saturating_sub(y);
        (width > 0 && height > 0).then_some([x, y, width, height])
    }
    fn bounds(self, s: &Stroke) -> Option<[u32; 4]> {
        let b = crate::group_bounds::bounds(s)?;
        self.rect([b.low.x, b.low.y], [b.high.x, b.high.y])
    }

    pub(super) fn target(
        self,
        target: &AiTarget,
        editor: &Editor,
    ) -> (Vec<String>, Option<[u32; 4]>) {
        let AiTarget::Controls { indices, .. } = target else {
            return (vec![], None);
        };
        let ids = indices
            .iter()
            .filter_map(|&i| editor.elements().get(i))
            .filter(|s| !is_privacy_redaction(s))
            .map(|s| s.annotation_id().to_owned())
            .collect();
        let region = target.image_bounds().and_then(|[x, y, w, h]| {
            self.rect([x as f32, y as f32], [(x + w) as f32, (y + h) as f32])
        });
        (ids, region)
    }
}

fn describe(tool: Tool) -> Option<(&'static str, ControlCategory)> {
    use ControlCategory::*;
    Some(match tool {
        Tool::Rectangle => ("rectangle", RoiShape),
        Tool::RoundedRectangle => ("rounded_rectangle", RoiShape),
        Tool::Ellipse => ("ellipse", RoiShape),
        Tool::Triangle => ("triangle", RoiShape),
        Tool::Polygon => ("polygon", RoiShape),
        Tool::SpotRect => ("spot_rect", Spotlight),
        Tool::SpotRounded => ("spot_rounded", Spotlight),
        Tool::SpotEllipse => ("spot_ellipse", Spotlight),
        Tool::Highlighter => ("highlighter", Highlighter),
        Tool::Arrow => ("arrow", Pointer),
        Tool::Line => ("line", Pointer),
        Tool::Bezier => ("bezier", Trajectory),
        Tool::Polyline => ("polyline", Trajectory),
        Tool::Brush => ("brush", FreehandBrush),
        Tool::Paintbrush => ("paintbrush", FreehandBrush),
        Tool::Text => ("text", TextNote),
        Tool::Serial => ("serial", SerialBadge),
        Tool::Magnifier => ("magnifier", Magnifier),
        _ => return None,
    })
}

fn bounded(raw: &str) -> String {
    sanitize_wire_prompt(raw)
        .map(|s| s.chars().take(400).collect())
        .unwrap_or_default()
}

fn overlaps([x, y, w, h]: [u32; 4], private: &[[u32; 4]]) -> bool {
    private
        .iter()
        .any(|&[a, b, c, d]| x < a + c && a < x + w && y < b + d && b < y + h)
}

fn control(s: &Stroke, frame: Frame, private: &[[u32; 4]]) -> Option<SceneControlSpec> {
    use Tool::*;
    let (tool, category) = describe(s.tool)?;
    let bounds = frame.bounds(s)?;
    let pivot = crate::rotation::center(&s.points);
    let point = |p: Point| {
        let p = crate::rotation::rotate(p, pivot, s.rotation);
        frame.map(p.x, p.y).map(|v| v.round() as i32)
    };
    let endpoints = if matches!(s.tool, Arrow | Line) || (s.tool == Bezier && s.arrow) {
        Some([point(*s.points.first()?), point(*s.points.last()?)])
    } else {
        None
    };
    let mut waypoints = Vec::new();
    if matches!(s.tool, Bezier | Polyline | Brush | Paintbrush | Highlighter) {
        let n = s.points.len().min(8);
        for i in 0..n {
            waypoints.push(point(s.points[i * (s.points.len() - 1) / (n - 1).max(1)]));
        }
    }
    let text = s.text.as_ref().map(|t| t.content());
    let serial_number = text
        .filter(|_| s.tool == Serial)
        .and_then(|n| n.parse().ok());
    let text = text
        .filter(|_| s.tool == Text && !overlaps(bounds, private))
        .map(bounded);
    let crate::stroke_style::Color(r, g, b) = s.color;
    Some(SceneControlSpec {
        annotation_id: s.annotation_id().to_owned(),
        tool: tool.into(),
        category,
        targeted: false,
        color_hex: format!("#{r:02x}{g:02x}{b:02x}"),
        filled: s.fill.is_some(),
        has_arrow: s.tool == Arrow || s.arrow,
        bounds,
        endpoints,
        waypoints,
        text,
        serial_number,
        pointer_tip: s.serial_handles().map(|p| point(p[1])),
        magnifier_zoom_pct: s.lens.map(|l| l.percent),
    })
}

pub(super) fn vectors(editor: &Editor, frame: Frame) -> (SceneManifest, Vec<[u32; 4]>) {
    let mut scene = SceneManifest {
        canvas_size: frame.size(),
        ..Default::default()
    };
    let mut private = Vec::new();
    let mut visible = Vec::new();
    for (i, s) in editor.elements().iter().enumerate() {
        if !editor.element_effective_visible(i) {
            continue;
        }
        if is_privacy_redaction(s) {
            scene.baked_redaction_count += 1;
            if let Some(bounds) = frame.bounds(s) {
                private.push(bounds);
            }
        } else {
            visible.push(s);
        }
    }
    scene.controls = visible
        .into_iter()
        .filter_map(|s| control(s, frame, &private))
        .collect();
    (scene, private)
}

pub(super) fn capture(state: &State, frame: Frame) -> SceneManifest {
    let c = state.canvas.borrow();
    let (mut scene, private) = vectors(&c.editor, frame);
    if let Some(layer) = c
        .translation
        .as_ref()
        .filter(|l| l.current(&c, None) && !c.crop_mode && !l.peek())
    {
        let document = state.extension_document.borrow();
        let overrides = document.translations.load(&layer.blocks.key);
        let map = layer.render.0.map;
        let mapped = |x, y| {
            [
                map.origin[0] + x as f32 * map.scale[0],
                map.origin[1] + y as f32 * map.scale[1],
            ]
        };
        let blocks = layer
            .blocks
            .items
            .iter()
            .take(MAX_BLOCKS)
            .filter_map(|b| {
                let rect = frame.rect(
                    mapped(b.rect.x, b.rect.y),
                    mapped(b.rect.right(), b.rect.bottom()),
                )?;
                if overlaps(rect, &private) {
                    return None;
                }
                let edited = overrides
                    .and_then(|ov| ov.edit(b.index))
                    .unwrap_or(&b.machine);
                Some(TranslationBlockSpec {
                    index: b.index,
                    rect,
                    source_text: bounded(&b.source),
                    translated_text: bounded(edited),
                })
            })
            .collect();
        let mode = match layer.mode {
            Mode::Inpaint => "inpaint",
            Mode::FrostedOverlay => "frosted_overlay",
        };
        scene.translation = Some(TranslationManifest {
            mode: mode.into(),
            blocks,
        });
    }
    scene
}
