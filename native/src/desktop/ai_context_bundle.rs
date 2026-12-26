//! Clipboard-only metadata for one leased, flattened PNG. Never serialize a
//! workspace, a source path, a plugin payload or a second image into the bundle.
use crate::{
    desktop::{export, image::Image, pin_egress_shortcuts, State},
    editor::{is_privacy_redaction, Editor, Stroke, Tool},
    group_bounds::{bounds, Bounds},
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
    dpi: u32,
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
    physical_size: [u32; 2],
    output_size: [u32; 2],
    dpi_scale_pct: u32,
    logical_dip_size: [u32; 2],
    solid_margin_trimmed: bool,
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
    normalized_target_1000: [u16; 2],
}

// Flattening hides pixels, but the editable label still has its
// original text. Fail closed on unknown geometry or excessive mask counts.
fn privacy_masks(editor: &Editor) -> Option<Vec<Bounds>> {
    let mut masks = Vec::new();
    for stroke in editor.elements().iter().filter(|s| is_privacy_redaction(s)) {
        if masks.len() == MAX_LABELS {
            return None;
        }
        // A snapped mask fills its four corners exactly; the brush radius
        // in group selection bounds would hide unrelated adjacent labels.
        if stroke.effect_rect {
            let [a, b, c, d] = stroke.points.as_slice() else {
                return None;
            };
            let rotate = Rotation::new(center(&stroke.points), stroke.rotation);
            let first = rotate.apply(*a);
            let mut rect = Bounds {
                low: first,
                high: first,
            };
            for p in [*b, *c, *d].map(|p| rotate.apply(p)) {
                rect.low.x = rect.low.x.min(p.x);
                rect.low.y = rect.low.y.min(p.y);
                rect.high.x = rect.high.x.max(p.x);
                rect.high.y = rect.high.y.max(p.y);
            }
            masks.push(rect);
        } else {
            masks.push(bounds(stroke)?);
        }
    }
    Some(masks)
}

fn clear_of_masks(stroke: &Stroke, masks: &[Bounds]) -> bool {
    masks.is_empty()
        || bounds(stroke).is_some_and(|label| {
            masks.iter().all(|m| {
                m.high.x < label.low.x
                    || label.high.x < m.low.x
                    || m.high.y < label.low.y
                    || label.high.y < m.low.y
            })
        })
}

impl Label {
    fn inside(&self, trim: otter_core::ai_vision_optimize::TrimRect) -> bool {
        let contains = |[x, y]: [f32; 2]| {
            (trim.x as f32..=(trim.x + trim.width) as f32).contains(&x)
                && (trim.y as f32..=(trim.y + trim.height) as f32).contains(&y)
        };
        contains(self.target) && self.corners.into_iter().all(contains)
    }
}

impl Context {
    pub(super) fn capture(
        s: &State,
        image: &Image,
        editor: &Editor,
        private: bool,
        dpi: u32,
    ) -> Result<Self> {
        let size = export::dimensions(image, Some(editor))?;
        let dpi = dpi.clamp(96, 768);
        if private {
            return Ok(Self {
                dpi,
                details: None,
                ocr: None,
            });
        }
        let c = s.canvas.borrow();
        let naming = c.source_naming();
        let dpi_scale_pct = (dpi * 100 + 48) / 96;
        let logical_dip_size = [
            ((size.0 as u64 * 96 + (dpi as u64 / 2)) / dpi as u64).max(1) as u32,
            ((size.1 as u64 * 96 + (dpi as u64 / 2)) / dpi as u64).max(1) as u32,
        ];
        let mut details = Details {
            coordinates: "PNG pixels, origin top-left, x right, y down",
            physical_size: [size.0, size.1],
            output_size: [size.0, size.1],
            dpi_scale_pct,
            logical_dip_size,
            solid_margin_trimmed: false,
            annotations: Vec::new(),
            omitted_labels: 0,
            capture: c
                .capture_source()
                .map(|source| capture_fields(&source.metadata())),
            source_app: naming.map(|m| m.app.clone()).unwrap_or_default(),
            window_title: naming.map(|m| m.title.clone()).unwrap_or_default(),
        };
        let map = Projection::new(editor, size);
        let masks = privacy_masks(editor);
        let mut remaining = MAX_LABEL_BYTES;
        for stroke in editor
            .elements()
            .iter()
            .filter(|s| matches!(s.tool, Tool::Serial | Tool::Text))
        {
            if details.annotations.len() < MAX_LABELS
                && masks.as_deref().is_some_and(|m| clear_of_masks(stroke, m))
            {
                if let Some(label) = map.label(stroke, remaining) {
                    remaining -= label.text.len();
                    details.annotations.push(label);
                    continue;
                }
            }
            details.omitted_labels += 1;
        }
        Ok(Self {
            dpi,
            details: Some(details),
            ocr: pin_egress_shortcuts::shareable_ocr(s),
        })
    }

    pub(super) fn ocr_current(&self, s: &State) -> bool {
        self.ocr.is_none() || self.ocr == pin_egress_shortcuts::shareable_ocr(s)
    }

    pub(super) fn publish(
        &self,
        path: &str,
        transform: &otter_core::ai_vision_optimize::Transform,
    ) -> Result<Zeroizing<String>> {
        let remapped = self.details.as_ref().map(|d| {
            // Never clamp a clipped annotation to the edge and disclose its full text.
            let annotations: Vec<_> = d
                .annotations
                .iter()
                .filter(|lbl| lbl.inside(transform.trim))
                .map(|lbl| {
                    let target = transform.map_point(lbl.target);
                    let normalized_target_1000 = transform.normalize_1000(target);
                    Label {
                        kind: lbl.kind,
                        text: lbl.text.clone(),
                        rgb: lbl.rgb,
                        corners: lbl.corners.map(|p| transform.map_point(p)),
                        target,
                        normalized_target_1000,
                    }
                })
                .collect();
            Details {
                coordinates: d.coordinates,
                physical_size: transform.physical_size,
                output_size: transform.output_size,
                dpi_scale_pct: (self.dpi * 100 + 48) / 96,
                logical_dip_size: d.logical_dip_size,
                solid_margin_trimmed: transform.solid_margin_trimmed,
                omitted_labels: d.omitted_labels + d.annotations.len() - annotations.len(),
                annotations,
                capture: d.capture.clone(),
                source_app: d.source_app.clone(),
                window_title: d.window_title.clone(),
            }
        });
        let data = Envelope {
            format: "otter.ai-context.v1",
            png_path: path,
            width: transform.output_size[0],
            height: transform.output_size[1],
            details: remapped.as_ref(),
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
        let mapped_target = self.point(target)?;
        let normalized_target_1000 = otter_core::ai_vision_optimize::Transform::identity(
            self.extent[0].max(1.0) as u32,
            self.extent[1].max(1.0) as u32,
        )
        .normalize_1000(mapped_target);
        Some(Label {
            kind,
            text: text.content().to_owned(),
            rgb: [r, g, b],
            corners: [tl?, tr?, br?, bl?],
            target: mapped_target,
            normalized_target_1000,
        })
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "ai_context_bundle_tests.rs"]
mod tests;
