//! Materialized CropView clips preserve editable source geometry and hide paint
//! on the discarded side independently of the new canvas frame.
use super::{EditError, Editor, Point, Stroke};
use crate::crop_geometry::Rect;

const LIMIT: f64 = 4_000_000.;

impl Stroke {
    pub fn visual_clip(&self) -> Option<Rect> {
        self.visual_clip
    }

    pub(crate) fn set_visual_clip(&mut self, clip: Rect) -> Result<(), EditError> {
        if !valid(clip) {
            return Err(EditError::InvalidPoint);
        }
        self.visual_clip = Some(clip);
        Ok(())
    }

    pub(crate) fn map_visual_clip(
        &mut self,
        map: impl Fn(Point) -> Point,
    ) -> Result<bool, EditError> {
        let Some(old) = self.visual_clip else {
            return Ok(true);
        };
        let [a, b] = [(old.x, old.y), (old.x + old.width, old.y + old.height)].map(|(x, y)| {
            map(Point {
                x: x as f32,
                y: y as f32,
            })
        });
        let (x, y) = (f64::from(a.x.min(b.x)), f64::from(a.y.min(b.y)));
        let clip = Rect {
            x,
            y,
            width: f64::from(a.x.max(b.x)) - x,
            height: f64::from(a.y.max(b.y)) - y,
        };
        if clip.width == 0. || clip.height == 0. {
            return Ok(false);
        }
        self.set_visual_clip(clip)?;
        Ok(true)
    }

    pub(super) fn translate_clip_from(&mut self, original: &Self, offset: Point) {
        self.visual_clip = original.visual_clip.map(|mut clip| {
            // Spotlight's clip bounds the document effect, not just its hole.
            if !self.tool.spotlight() {
                clip.x += f64::from(offset.x);
                clip.y += f64::from(offset.y);
            }
            clip
        });
    }
}

impl Editor {
    pub(crate) fn restore_visual_clip(&mut self, clip: Rect) -> Result<(), EditError> {
        self.elements
            .last_mut()
            .ok_or(EditError::InvalidPoint)?
            .set_visual_clip(clip)
    }
}

fn valid(clip: Rect) -> bool {
    clip.width > 0.
        && clip.height > 0.
        && [clip.x, clip.y, clip.x + clip.width, clip.y + clip.height]
            .into_iter()
            .all(|n| n.is_finite() && n.abs() <= LIMIT)
}
