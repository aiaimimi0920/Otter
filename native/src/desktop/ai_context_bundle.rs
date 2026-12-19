//! Clipboard-only metadata for one leased, flattened PNG. Never serialize a
//! workspace, a source path, a plugin payload or a second image into the bundle.
use crate::{
    desktop::{export, image::Image, pin_egress_shortcuts, State},
    editor::{Editor, Stroke, Tool},
    rotation::{center, Rotation},
    viewport::Point,
};
use serde::Serialize;
use serde_json::{Map, Value};
use windows::core::Result;
use zeroize::Zeroizing;

const MAX_LABELS: usize = 256;
const MAX_LABEL_BYTES: usize = 64 * 1024;
const MAX_JSON_BYTES: usize = 1024 * 1024;

pub(super) struct Context {
    size: (u32, u32),
    details: Option<Details>,
    ocr: Option<Zeroizing<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Envelope<'a> {
    format: &'static str,
    png_path: &'a str,
    width: u32,
    height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<&'a Details>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ocr_text: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    coordinates: &'static str,
    annotations: Vec<Label>,
    omitted_labels: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture: Option<Value>,
    #[serde(skip_serializing_if = "String::is_empty")]
    source_app: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    window_title: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Label {
    kind: &'static str,
    text: String,
    rgb: [u8; 3],
    corners: [[f32; 2]; 4],
    target: [f32; 2],
}

impl Context {
    pub(super) fn capture(
        s: &State,
        image: &Image,
        editor: &Editor,
        private: bool,
    ) -> Result<Self> {
        let size = export::dimensions(image, Some(editor))?;
        if private {
            return Ok(Self {
                size,
                details: None,
                ocr: None,
            });
        }
        let c = s.canvas.borrow();
        let naming = c.source_naming();
        let mut details = Details {
            coordinates: "PNG pixels, origin top-left, x right, y down",
            annotations: Vec::new(),
            omitted_labels: 0,
            capture: c
                .capture_source()
                .map(|source| capture_fields(&source.metadata())),
            source_app: naming.map(|m| m.app.clone()).unwrap_or_default(),
            window_title: naming.map(|m| m.title.clone()).unwrap_or_default(),
        };
        let map = Projection::new(editor, size);
        let mut remaining = MAX_LABEL_BYTES;
        for stroke in editor
            .elements()
            .iter()
            .filter(|s| matches!(s.tool, Tool::Serial | Tool::Text))
        {
            if details.annotations.len() < MAX_LABELS {
                if let Some(label) = map.label(stroke, remaining) {
                    remaining -= label.text.len();
                    details.annotations.push(label);
                    continue;
                }
            }
            details.omitted_labels += 1;
        }
        Ok(Self {
            size,
            details: Some(details),
            ocr: pin_egress_shortcuts::shareable_ocr(s),
        })
    }

    pub(super) fn ocr_current(&self, s: &State) -> bool {
        self.ocr.is_none() || self.ocr == pin_egress_shortcuts::shareable_ocr(s)
    }

    pub(super) fn publish(&self, path: &str) -> Result<Zeroizing<String>> {
        let data = Envelope {
            format: "otter.ai-context.v1",
            png_path: path,
            width: self.size.0,
            height: self.size.1,
            details: self.details.as_ref(),
            ocr_text: self.ocr.as_deref().map(String::as_str),
        };
        let json =
            Zeroizing::new(otter_core::json_utf8::to_string(&data).map_err(|_| super::failure())?);
        // The text clipboard API truncates oversized offers: never deliver broken JSON.
        if json.len() > MAX_JSON_BYTES {
            return Err(super::failure());
        }
        Ok(json)
    }
}

// Old session metadata can preserve arbitrary extension fields, including
// nested extensions inside sourceRect. Keep only the known scalar fields.
fn capture_fields(meta: &Value) -> Value {
    let mut fields = Map::new();
    for key in [
        "kind",
        "dynamicRange",
        "bitDepth",
        "colorSpace",
        "captureBackend",
        "downgradedFromHdr",
        "scrollAxis",
        "otterNativeSourceCoordinates",
    ] {
        let value = &meta[key];
        if value.is_string() || value.is_boolean() || value.is_number() {
            otter_core::btree::put_json(&mut fields, key, value.clone());
        }
    }
    let rect = &meta["sourceRect"];
    let mut rect_map = Map::new();
    for key in ["x", "y", "w", "h"] {
        if rect[key].is_number() {
            otter_core::btree::put_json(&mut rect_map, key, rect[key].clone());
        }
    }
    if !rect_map.is_empty() {
        otter_core::btree::put_json(&mut fields, "sourceRect", Value::Object(rect_map));
    }
    Value::Object(fields)
}

struct Projection {
    origin: [f32; 2],
    scale: [f32; 2],
    extent: [f32; 2],
}

impl Projection {
    // Same transform as export_paint, including nonuniform fractional crops.
    // Mirroring and quarter turns already transform the editor's vectors.
    fn new(editor: &Editor, size: (u32, u32)) -> Self {
        let extent = [size.0 as f32, size.1 as f32];
        let (origin, scale) = editor.annotation_frame().map_or(([0.; 2], [1.; 2]), |r| {
            (
                [r.x as f32, r.y as f32],
                [extent[0] / r.width as f32, extent[1] / r.height as f32],
            )
        });
        Self {
            origin,
            scale,
            extent,
        }
    }

    fn point(&self, p: Point) -> Option<[f32; 2]> {
        let xy = [
            (p.x - self.origin[0]) * self.scale[0],
            (p.y - self.origin[1]) * self.scale[1],
        ];
        (0..2)
            .all(|i| (0.0..=self.extent[i]).contains(&xy[i]))
            .then_some(xy)
    }

    fn label(&self, stroke: &Stroke, remaining: usize) -> Option<Label> {
        let text = stroke.text.as_ref()?;
        if text.content().len() > remaining
            || stroke.visual_clip().is_some()
            || stroke.opacity <= 0.
            || stroke.paint_alpha.stroke() <= 0.
        {
            return None;
        }
        let [a, b] = stroke.points.as_slice() else {
            return None;
        };
        let c = center(&stroke.points);
        let rotate = Rotation::new(c, stroke.rotation);
        let [tl, tr, br, bl] = [*a, Point { x: b.x, y: a.y }, *b, Point { x: a.x, y: b.y }]
            .map(|p| self.point(rotate.apply(p)));
        // Unlike the text leader (document coordinates), a serial arrow's
        // endpoint is expressed in the circle's local axes.
        let (kind, target) = if stroke.tool == Tool::Serial {
            (
                "badge",
                stroke
                    .serial_handles()
                    .map_or(c, |pair| rotate.apply(pair[1])),
            )
        } else if let Some(tip) = text.callout() {
            ("callout", tip)
        } else {
            ("text", c)
        };
        let crate::stroke_style::Color(r, g, b) = stroke.color;
        Some(Label {
            kind,
            text: text.content().to_owned(),
            rgb: [r, g, b],
            corners: [tl?, tr?, br?, bl?],
            target: self.point(target)?,
        })
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "ai_context_bundle_tests.rs"]
mod tests;
