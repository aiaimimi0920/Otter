//! A gesture owns only bounded OCR geometry from this pin, never OCR text.
//! The rectangle shown while dragging is the rectangle committed on release.
use super::Canvas;
use crate::{editor::Editor, unit_attachment_store::Store, viewport::Point};
use serde_json::Value;

const HIT_MARGIN: f32 = 3.0;
const MAX_BOXES: usize = 128;

/// Geometry-only text line rectangles in source pixel space (never retains OCR text).
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct SnapGeometry {
    pub(in crate::desktop) source_width: f64,
    pub(in crate::desktop) source_height: f64,
    pub(in crate::desktop) rects: Vec<[f64; 4]>,
}

impl SnapGeometry {
    pub(in crate::desktop) fn from_payload(payload: &Value) -> Option<Self> {
        let (w, h) = (
            payload["sourceWidth"].as_f64()?,
            payload["sourceHeight"].as_f64()?,
        );
        if ![w, h].iter().all(|n| (1.0..=100000.).contains(n)) {
            return None;
        }
        let list = payload["textBlocks"].as_array()?;
        if list.len() > MAX_BOXES {
            return None;
        }
        let mut rects = Vec::with_capacity(list.len());
        for v in list {
            let (x, y, width, height) = (
                v["left"].as_f64()?,
                v["top"].as_f64()?,
                v["width"].as_f64()?,
                v["height"].as_f64()?,
            );
            if x < 0.
                || y < 0.
                || width <= 0.
                || height <= 0.
                || x + width > w + 1.
                || y + height > h + 1.
            {
                return None;
            }
            rects.push([x, y, width, height]);
        }
        (!rects.is_empty()).then_some(Self {
            source_width: w,
            source_height: h,
            rects,
        })
    }

    pub(in crate::desktop) fn from_document(
        doc: &otter_core::native_ocr_text::OcrDocument,
    ) -> Option<Self> {
        let (w, h) = (f64::from(doc.source_width), f64::from(doc.source_height));
        if w < 1.0 || h < 1.0 {
            return None;
        }
        let rects: Vec<[f64; 4]> = doc
            .lines
            .iter()
            .filter(|l| !l.text.trim().is_empty() && l.width > 0.0 && l.height > 0.0)
            .take(MAX_BOXES)
            .map(|l| [l.left.max(0.0), l.top.max(0.0), l.width, l.height])
            .filter(|&[x, y, rw, rh]| x + rw <= w + 1.0 && y + rh <= h + 1.0)
            .collect();
        (!rects.is_empty()).then_some(Self {
            source_width: w,
            source_height: h,
            rects,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Bounds {
    a: Point,
    b: Point,
}
impl Bounds {
    fn overlaps(self, other: Self) -> bool {
        self.a.x <= other.b.x
            && self.b.x >= other.a.x
            && self.a.y <= other.b.y
            && self.b.y >= other.a.y
    }
    fn inflated(self, pad: f32) -> Self {
        Self {
            a: Point {
                x: self.a.x - pad,
                y: self.a.y - pad,
            },
            b: Point {
                x: self.b.x + pad,
                y: self.b.y + pad,
            },
        }
    }
    fn union(self, other: Self) -> Self {
        Self {
            a: Point {
                x: self.a.x.min(other.a.x),
                y: self.a.y.min(other.a.y),
            },
            b: Point {
                x: self.b.x.max(other.b.x),
                y: self.b.y.max(other.b.y),
            },
        }
    }
    fn at(p: Point) -> Self {
        Self { a: p, b: p }
    }
}
pub(in crate::desktop) struct Gesture {
    boxes: Vec<Bounds>,
    anchor: Point,
}
impl Gesture {
    #[cfg(test)]
    fn read(payload: &Value, frame: Bounds, start: Point) -> Option<Self> {
        let geom = SnapGeometry::from_payload(payload)?;
        Self::from_geometry(&geom, frame, start)
    }

    fn from_geometry(geom: &SnapGeometry, frame: Bounds, start: Point) -> Option<Self> {
        let (w, h) = (geom.source_width, geom.source_height);
        // Keep the affine map in source precision. Rounding a normalized fraction to f32
        // first can push an exact pixel edge into the next pixel of the mask.
        let map = |a: f32, b: f32, value: f64, extent: f64| {
            (f64::from(a) + value * (f64::from(b) - f64::from(a)) / extent) as f32
        };
        let convert = |x: f64, y: f64| Point {
            x: map(frame.a.x, frame.b.x, x, w),
            y: map(frame.a.y, frame.b.y, y, h),
        };
        let mut boxes = Vec::with_capacity(geom.rects.len());
        for &[x, y, width, height] in &geom.rects {
            let rect = Bounds {
                a: convert(x, y),
                b: convert((x + width).min(w), (y + height).min(h)),
            };
            if rect.a.x >= rect.b.x || rect.a.y >= rect.b.y {
                return None;
            }
            boxes.push(rect);
        }
        (!boxes.is_empty()).then_some(Self {
            boxes,
            anchor: start,
        })
    }

    fn hit(&self, end: Point) -> Option<Bounds> {
        let drag = Bounds::at(self.anchor).union(Bounds::at(end));
        let probe = drag.inflated(HIT_MARGIN);
        let snapped = self
            .boxes
            .iter()
            .copied()
            .filter(|b| b.overlaps(probe))
            .reduce(Bounds::union);
        snapped.or_else(|| (drag.b.x > drag.a.x && drag.b.y > drag.a.y).then_some(drag))
    }

    pub(in crate::desktop) fn update(&self, editor: &mut Editor, end: Point) -> bool {
        let Some(b) = self.hit(end) else {
            return false;
        };
        match editor.snap_effect_rect(b.a, b.b) {
            Ok(changed) => changed,
            Err(error) => {
                eprintln!("native-redaction-snap: {error:?}");
                editor.cancel()
            }
        }
    }
}

pub(in crate::desktop) fn store_geometry(store: &Store) -> Option<SnapGeometry> {
    store
        .items()
        .iter()
        .find(|i| {
            i.attachment.plugin() == crate::extension_visual::OCR
                && i.attachment.type_id() == crate::extension_visual::OCR_RESULT
                && i.attachment.schema() == "1"
        })
        .and_then(|item| item.attachment.payload())
        .and_then(SnapGeometry::from_payload)
}

pub(super) fn begin(c: &mut Canvas, point: Point, geometry: Option<&SnapGeometry>) -> bool {
    let Some(start) = c.image_point(point, false) else {
        return false;
    };
    let Some(geometry) = geometry else {
        return false;
    };
    let Some(image) = c.image.as_ref() else {
        return false;
    };
    let frame = c.editor.annotation_frame().map_or(
        Bounds {
            a: Point::default(),
            b: Point {
                x: image.width as f32,
                y: image.height as f32,
            },
        },
        |r| Bounds {
            a: Point {
                x: r.x as f32,
                y: r.y as f32,
            },
            b: Point {
                x: (r.x + r.width) as f32,
                y: (r.y + r.height) as f32,
            },
        },
    );
    if let Some(g) = Gesture::from_geometry(geometry, frame, start) {
        if !c.editor.draft().is_some_and(|s| s.effect_rect) {
            let _ = c.editor.mark_effect_rect();
        }
        let _ = g.update(&mut c.editor, start);
        c.redaction_snap = Some(g);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geometry_only_snap_expands_drag_and_keeps_one_undo() {
        let p = |x, y| Point { x, y };
        let mut data = serde_json::json!({"sourceWidth":100,"sourceHeight":50,"textBlocks":[
            {"left":10,"top":10,"width":20,"height":8},
            {"left":35,"top":20,"width":15,"height":10}]});
        let frame = Bounds {
            a: p(-10., 5.),
            b: p(190., 105.),
        };
        let start = p(12., 26.);
        let g = Gesture::read(&data, frame, start).unwrap();
        let mut editor = Editor::default();
        editor.begin(crate::editor::Tool::Mosaic, start).unwrap();
        assert!(g.update(&mut editor, p(62., 46.)));
        assert!(editor.commit());
        assert_eq!(editor.elements()[0].points[0], p(10., 25.));
        assert_eq!(editor.elements()[0].points[2], p(90., 65.));
        assert!(editor.undo());
        assert!(!editor.undo());
        // Starting Alt-drag in whitespace/margin outside a text block still snaps cleanly once crossing text.
        let margin_start = p(2., 26.);
        let g2 = Gesture::read(&data, frame, margin_start).unwrap();
        editor
            .begin(crate::editor::Tool::Mosaic, margin_start)
            .unwrap();
        editor.mark_effect_rect().unwrap();
        assert!(!g2.update(&mut editor, margin_start));
        assert!(
            editor.draft().is_some(),
            "zero-area start must not cancel draft"
        );
        assert!(g2.update(&mut editor, p(30., 32.)));
        assert!(editor.commit());
        assert_eq!(editor.elements()[0].points[0], p(10., 25.));
        assert_eq!(editor.elements()[0].points[2], p(50., 41.));

        // Sequential 2nd mosaic stroke continues snapping using geometry-only SnapGeometry
        // even after the 1st mosaic invalidated `matches_recognition_source`.
        let stamp = editor.document_stamp();
        let geom = SnapGeometry::from_payload(&data).unwrap();
        let g3 = Gesture::from_geometry(&geom, frame, p(62., 46.)).unwrap();
        editor
            .begin(crate::editor::Tool::Mosaic, p(62., 46.))
            .unwrap();
        editor.mark_effect_rect().unwrap();
        assert!(g3.update(&mut editor, p(88., 64.)));
        assert!(editor.commit());
        assert_eq!(editor.elements()[1].points[0], p(60., 45.));
        assert_eq!(editor.elements()[1].points[2], p(90., 65.));
        assert!(!stamp.matches_recognition_source(&editor));
        assert!(stamp.matches_snap_geometry(&editor));

        // A solid mask and a blur use the same exact edges, including a reverse drag.
        let reverse = Gesture::from_geometry(&geom, frame, p(48., 40.)).unwrap();
        editor.set_style(
            editor
                .style()
                .with_solid_mask(Some(crate::stroke_style::Color(0, 0, 0))),
        );
        editor
            .begin(crate::editor::Tool::Mosaic, p(48., 40.))
            .unwrap();
        assert!(reverse.update(&mut editor, start));
        assert!(editor.commit());
        assert!(editor.elements()[2].solid_mask.is_some());
        editor.set_style(editor.style().with_solid_mask(None));
        let blur =
            crate::blur_image::BlurImage::new(200, 100, vec![0; 200 * 100 * 4].into(), 8).unwrap();
        assert!(editor.begin_blur(p(48., 40.), blur).unwrap());
        assert!(reverse.update(&mut editor, start));
        assert!(editor.commit());
        assert!(stamp.matches_snap_geometry(&editor));
        for stroke in &editor.elements()[2..] {
            assert_eq!(stroke.points[0], p(10., 25.));
            assert_eq!(stroke.points[2], p(50., 41.));
        }
        assert!(editor.undo());
        assert_eq!(editor.elements().len(), 3);
        data["textBlocks"][0]["width"] = 999.into();
        assert!(Gesture::read(&data, frame, start).is_none());
    }
}
