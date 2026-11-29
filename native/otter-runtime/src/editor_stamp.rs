//! Review stamps use the serial badge's existing editable vector/text wire
//! representation. Only creation changes: drag sets radius, never a leader.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Pass,
    Issue,
    Warning,
    Question,
}
impl Mark {
    pub fn next(current: Option<Self>) -> Option<Self> {
        match current {
            None => Some(Self::Pass),
            Some(Self::Pass) => Some(Self::Issue),
            Some(Self::Issue) => Some(Self::Warning),
            Some(Self::Warning) => Some(Self::Question),
            Some(Self::Question) => None,
        }
    }
    pub fn glyph(self) -> &'static str {
        match self {
            Self::Pass => "✓",
            Self::Issue => "✗",
            Self::Warning => "!",
            Self::Question => "?",
        }
    }
}
impl Stroke {
    pub fn review_mark(&self) -> Option<Mark> {
        if self.tool != Tool::Serial {
            return None;
        }
        match self.text.as_ref()?.content() {
            "✓" => Some(Mark::Pass),
            "✗" => Some(Mark::Issue),
            "!" => Some(Mark::Warning),
            "?" => Some(Mark::Question),
            _ => None,
        }
    }
    pub(super) fn resize_stamp_draft(&mut self, p: Point) -> Result<bool, EditError> {
        let [a, b] = self.points.as_slice() else {
            return Err(EditError::InvalidPoint);
        };
        let c = Point {
            x: (a.x + b.x) * 0.5,
            y: (a.y + b.y) * 0.5,
        };
        let distance = (p.x - c.x).hypot(p.y - c.y);
        // A click (including its release) preserves the configured badge radius.
        if distance < 2. {
            return Ok(false);
        }
        let radius = distance.round().clamp(8., 999.);
        let points = [
            Point {
                x: c.x - radius,
                y: c.y - radius,
            },
            Point {
                x: c.x + radius,
                y: c.y + radius,
            },
        ];
        if self.points == points {
            return Ok(false);
        }
        validate(points[0])?;
        validate(points[1])?;
        let text = self
            .text
            .as_ref()
            .and_then(|t| t.with_font_size((radius * 1.15).round().max(10.)))
            .ok_or(EditError::InvalidPoint)?;
        self.points.copy_from_slice(&points);
        self.text = Some(text);
        self.width = (radius / 7.).round().max(1.);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stamps_resize_as_one_transaction_without_consuming_sequence_numbers() {
        let mut editor = Editor::default();
        let c = Point { x: 30., y: 30. };
        let mut mark = None;
        for expected in ["✓", "✗", "!", "?"] {
            mark = Mark::next(mark);
            assert!(editor.begin_badge(c, 14., "Segoe UI", None, mark).unwrap());
            assert!(!editor.extend(c).unwrap());
            assert!(editor.extend(Point { x: 30., y: 55. }).unwrap());
            assert!(editor.commit());
            let s = editor.elements().last().unwrap();
            assert_eq!(s.points, [Point { x: 5., y: 5. }, Point { x: 55., y: 55. }]);
            assert!(s.serial_arrow_tip.is_none());
            assert_eq!(s.text.as_ref().unwrap().content(), expected);
            assert_eq!(s.text.as_ref().unwrap().font_size(), 29.);
            assert!(editor.undo());
            assert!(editor.redo());
            assert_eq!(editor.serial_count(), 0);
        }
        assert!(Mark::next(mark).is_none());
        assert!(editor
            .begin_badge(c, 14., "Segoe UI", None, Some(Mark::Pass))
            .unwrap());
        assert!(editor.cancel());
        assert_eq!(editor.elements().len(), 4);
        assert!(editor.begin_serial(c, 14., "Segoe UI", None).unwrap());
        assert!(editor.commit());
        assert_eq!(editor.serial_count(), 1);
        assert_eq!(editor.elements()[4].text.as_ref().unwrap().content(), "1");
    }
}
