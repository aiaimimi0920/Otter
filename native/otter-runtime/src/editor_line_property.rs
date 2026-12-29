//! Path properties that change the tool need a complete replacement history entry, not just a StrokeStyle.
use super::*;
impl Editor {
    pub fn set_line_arrow(&mut self, index: usize, enabled: bool) -> Result<bool, EditError> {
        let Some(source) = self.elements.get(index) else {
            return Ok(false);
        };
        if !matches!(source.tool, Tool::Line | Tool::Arrow | Tool::Bezier) {
            return Ok(false);
        }
        let active = source.tool == Tool::Arrow || source.arrow;
        if active == enabled {
            return Ok(false);
        }
        self.change_path_property(index, |changed| {
            if changed.tool == Tool::Arrow {
                changed.tool = Tool::Line;
            }
            changed.arrow = enabled;
        })
    }

    pub fn set_brush_highlighter(
        &mut self,
        index: usize,
        enabled: bool,
    ) -> Result<bool, EditError> {
        let Some(source) = self.elements.get(index) else {
            return Ok(false);
        };
        // Paintbrush has pressure data and cannot be converted to a plain sampled path.
        let next = match (source.tool, enabled) {
            (Tool::Brush, true) => Tool::Highlighter,
            (Tool::Highlighter, false) => Tool::Brush,
            _ => return Ok(false),
        };
        self.change_path_property(index, |changed| changed.tool = next)
    }

    /// Both drawing and hit testing distinguish the rectangular tools by kind, not by radius.
    pub fn set_rectangle_radius(&mut self, index: usize, radius: f32) -> Result<bool, EditError> {
        let Some(source) = self.elements.get(index) else {
            return Ok(false);
        };
        if !matches!(source.tool, Tool::Rectangle | Tool::RoundedRectangle) {
            return Ok(false);
        }
        let style = source
            .style()
            .with_corner_radius_value(radius)
            .ok_or(EditError::InvalidPoint)?;
        let tool = if radius > 0. {
            Tool::RoundedRectangle
        } else {
            Tool::Rectangle
        };
        if source.tool == tool {
            return Ok(self.restyle(index, style));
        }
        self.change_path_property(index, |changed| {
            changed.tool = tool;
            changed.corner_radius = radius;
        })
    }

    fn change_path_property(
        &mut self,
        index: usize,
        update: impl FnOnce(&mut Stroke),
    ) -> Result<bool, EditError> {
        if self.draft.is_some() {
            return Ok(false);
        }
        let source = &self.elements[index];
        if self.retained_points + source.points.len() > MAX_TOTAL_POINTS {
            return Err(EditError::BudgetExceeded);
        }
        let old = source.clone();
        update(&mut self.elements[index]);
        self.retained_points += old.points.len();
        self.retained_points -= self.history.record(Entry::replaced(index, old));
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brush_highlighter_switch_preserves_identity_and_rejects_unrelated_or_busy_paths() {
        let mut editor = Editor::default();
        for tool in [Tool::Brush, Tool::Paintbrush] {
            editor.begin(tool, Point { x: 1., y: 2. }).unwrap();
            editor.extend(Point { x: 20., y: 24. }).unwrap();
            assert!(editor.commit());
        }
        let before = editor.elements()[0].clone();
        let revision = editor.revision();
        assert!(!editor.set_brush_highlighter(0, false).unwrap());
        assert!(!editor.set_brush_highlighter(1, true).unwrap());
        assert!(!editor.set_brush_highlighter(2, true).unwrap());
        editor.begin(Tool::Brush, Point::default()).unwrap();
        assert!(!editor.set_brush_highlighter(0, true).unwrap());
        editor.cancel();
        assert_eq!(editor.revision(), revision);
        assert!(editor.set_brush_highlighter(0, true).unwrap());
        let after = &editor.elements()[0];
        assert_eq!(after.tool, Tool::Highlighter);
        assert_eq!(after.annotation_id(), before.annotation_id());
        assert_eq!(after.points, before.points);
        assert_eq!(after.style(), before.style());
        assert_eq!(editor.elements()[1].tool, Tool::Paintbrush);
        assert!(editor.undo());
        assert_eq!(editor.elements()[0].tool, Tool::Brush);
        assert!(editor.redo());
        assert_eq!(editor.elements()[0].tool, Tool::Highlighter);
        assert!(editor.set_brush_highlighter(0, false).unwrap());
        assert_eq!(editor.elements()[0].tool, Tool::Brush);
    }
}
