//! Callout tips live in document coordinates, independent of the wrapped box.
//! Convert to its local axes only for drawing or dragging a rotated label.
use super::*;
impl Stroke {
    pub fn callout_handles(&self) -> Option<[Point; 2]> {
        let tip = self.text.as_ref()?.callout()?;
        if self.tool != Tool::Text || self.points.len() != 2 {
            return None;
        }
        let c = crate::rotation::center(&self.points);
        Some([c, crate::rotation::rotate(tip, c, -self.rotation)])
    }
    pub fn callout_triangle(&self) -> Option<[Point; 3]> {
        let [c, p] = self.callout_handles()?;
        let [a, b] = self.points.as_slice() else {
            return None;
        };
        let hx = (b.x - a.x).abs() * 0.5;
        let hy = (b.y - a.y).abs() * 0.5;
        if hx <= 0. || hy <= 0. {
            return None;
        }
        // Attach on the side where the trajectory leaves the box. Its tip may
        // have doubled back inside; that must not suppress the exposed path.
        let direction = self
            .text
            .as_ref()?
            .curve()
            .iter()
            .map(|&q| crate::rotation::rotate(q, c, -self.rotation))
            .find(|q| (q.x - c.x).abs() > hx || (q.y - c.y).abs() > hy)
            .unwrap_or(p);
        let dx = direction.x - c.x;
        let dy = direction.y - c.y;
        if dx.abs() <= hx && dy.abs() <= hy {
            return None;
        }
        if dx.abs() * hy > dy.abs() * hx {
            let x = c.x + dx.signum() * hx;
            let span = hy.min(8.) * 0.7;
            let y = (c.y + dy * hx / dx.abs()).clamp(c.y - hy + span, c.y + hy - span);
            Some([Point { x, y: y - span }, p, Point { x, y: y + span }])
        } else {
            let y = c.y + dy.signum() * hy;
            let span = hx.min(8.) * 0.7;
            let x = (c.x + dx * hy / dy.abs()).clamp(c.x - hx + span, c.x + hx - span);
            Some([Point { x: x - span, y }, p, Point { x: x + span, y }])
        }
    }
    pub fn preview_callout_handle(
        &self,
        index: usize,
        local: Point,
    ) -> Result<Option<Self>, EditError> {
        let Some([center, _]) = self.callout_handles() else {
            return Ok(None);
        };
        let world = crate::rotation::rotate(local, center, self.rotation);
        validate(world)?;
        let mut next = self.clone();
        match index {
            0 => {
                for p in &mut next.points {
                    p.x += world.x - center.x;
                    p.y += world.y - center.y;
                    validate(*p)?;
                }
            }
            1 => {
                next.text = Some(
                    self.text
                        .clone()
                        .unwrap()
                        .with_callout(world)
                        .ok_or(EditError::InvalidPoint)?
                        .with_curve(&[])
                        .ok_or(EditError::InvalidPoint)?,
                );
            }
            _ => return Ok(None),
        }
        Ok(Some(next))
    }
}
impl Editor {
    pub fn move_callout_handle(
        &mut self,
        index: usize,
        handle: usize,
        p: Point,
    ) -> Result<bool, EditError> {
        let Some(s) = self.elements.get(index) else {
            return Ok(false);
        };
        let Some(next) = s.preview_callout_handle(handle, p)? else {
            return Ok(false);
        };
        self.commit_label_preview(index, next)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callout_sides_fixed_tip_independent_retarget_and_undo() {
        use crate::text_annotation::{TextAnnotation, TextBox};
        let p = |x, y| Point { x, y };
        let tip = p(-25., 15.);
        let text = TextAnnotation::new("one\ntwo", "Segoe UI", 12., false)
            .unwrap()
            .with_geometry(TextBox::new(60., 4.))
            .with_callout(tip)
            .unwrap();
        let mut e = Editor::default();
        assert_eq!(
            e.insert_text(p(0., 0.), p(60., 30.), text).unwrap(),
            Some(0)
        );
        for (center, vertical, edge) in [
            (p(30., 15.), true, 0.),
            (p(-75., 15.), true, -45.),
            (p(-25., 55.), false, 40.),
            (p(-25., -35.), false, -20.),
        ] {
            let before = e.elements()[0].points.clone();
            let moved = e.move_callout_handle(0, 0, center).unwrap();
            let s = &e.elements()[0];
            assert_eq!(s.text.as_ref().unwrap().callout(), Some(tip));
            let [a, t, b] = s.callout_triangle().unwrap();
            assert_eq!(t, tip);
            if vertical {
                assert_eq!((a.x, b.x), (edge, edge));
            } else {
                assert_eq!((a.y, b.y), (edge, edge));
            }
            if moved {
                assert!(e.undo());
                assert_eq!(e.elements()[0].points, before);
                assert!(e.redo());
            }
        }
        let bounds = e.elements()[0].points.clone();
        assert!(e.move_callout_handle(0, 1, p(12., 20.)).unwrap());
        assert_eq!(e.elements()[0].points, bounds);
        assert!(e.undo());
        assert_eq!(e.elements()[0].text.as_ref().unwrap().callout(), Some(tip));
        let curve = [p(-10., 12.), p(-18., 14.)];
        let curved = TextAnnotation::new("one\ntwo", "Segoe UI", 12., false)
            .unwrap()
            .with_geometry(TextBox::new(60., 4.))
            .with_callout(tip)
            .unwrap()
            .with_curve(&curve)
            .unwrap();
        e.replace_text(0, p(60., 30.), curved).unwrap();
        assert_eq!(e.elements()[0].text.as_ref().unwrap().curve(), &curve);
        assert!(e.move_callout_handle(0, 1, p(12., 20.)).unwrap());
        assert!(e.elements()[0].text.as_ref().unwrap().curve().is_empty());
        assert!(e.undo());
        assert_eq!(e.elements()[0].text.as_ref().unwrap().curve(), &curve);
    }
}
