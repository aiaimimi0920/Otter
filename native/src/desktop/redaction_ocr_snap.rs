//! A gesture owns only bounded OCR geometry from this pin, never OCR text.
//! The rectangle shown while dragging is the rectangle committed on release.
use super::Canvas;
use crate::{editor::Editor, unit_attachment_store::Store, viewport::Point};
use serde_json::Value;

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
    fn read(payload: &Value, frame: Bounds, start: Point) -> Option<Self> {
        let (w, h) = (
            payload["sourceWidth"].as_f64()?,
            payload["sourceHeight"].as_f64()?,
        );
        if ![w, h].iter().all(|n| (1.0..=100000.).contains(n)) {
            return None;
        }
        let list = payload["textBlocks"].as_array()?;
        if list.len() > 128 {
            return None;
        }
        let convert = |x: f64, y: f64| Point {
            x: frame.a.x + (x / w) as f32 * (frame.b.x - frame.a.x),
            y: frame.a.y + (y / h) as f32 * (frame.b.y - frame.a.y),
        };
        let mut boxes = Vec::with_capacity(list.len());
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
            let rect = Bounds {
                a: convert(x, y),
                b: convert((x + width).min(w), (y + height).min(h)),
            };
            if rect.a.x >= rect.b.x || rect.a.y >= rect.b.y {
                return None;
            }
            boxes.push(rect);
        }
        boxes
            .iter()
            .any(|b| b.overlaps(Bounds::at(start)))
            .then_some(Self {
                boxes,
                anchor: start,
            })
    }
    fn hit(&self, end: Point) -> Bounds {
        let drag = Bounds::at(self.anchor).union(Bounds::at(end));
        self.boxes
            .iter()
            .copied()
            .filter(|b| b.overlaps(drag))
            .fold(drag, Bounds::union)
    }
    pub(in crate::desktop) fn update(&self, editor: &mut Editor, end: Point) -> bool {
        let b = self.hit(end);
        match editor.snap_effect_rect(b.a, b.b) {
            Ok(changed) => changed,
            Err(error) => {
                eprintln!("native-redaction-snap: {error:?}");
                editor.cancel()
            }
        }
    }
}
pub(super) fn begin(c: &mut Canvas, point: Point, store: &Store) {
    let Some(start) = c.image_point(point, false) else {
        return;
    };
    let Some(item) = store.items().iter().find(|i| {
        i.attachment.plugin() == crate::extension_visual::OCR
            && i.attachment.type_id() == crate::extension_visual::OCR_RESULT
            && i.attachment.schema() == "1"
    }) else {
        return;
    };
    let Some(payload) = item.attachment.payload() else {
        return;
    };
    let Some(image) = c.image.as_ref() else {
        return;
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
    if let Some(g) = Gesture::read(payload, frame, start) {
        if g.update(&mut c.editor, start) {
            c.redaction_snap = Some(g);
        }
    }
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
        data["textBlocks"][0]["width"] = 999.into();
        assert!(Gesture::read(&data, frame, start).is_none());
    }
}
