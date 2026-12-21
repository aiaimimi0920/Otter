//! Adapt input timing into draft brush weights; advance timing only after actually accepting points and never persist timestamps on commit.
use super::*;

impl Editor {
    /// Ordinary brush glow does not switch tools; drafts/history reuse original highlighter layers/serialization.
    pub fn begin_brush_highlighter(&mut self, point: Point) -> Result<bool, EditError> {
        let started = self.begin(Tool::Brush, point)?;
        if started {
            self.draft_brush_highlighter = true;
            self.draft.as_mut().unwrap().tool = Tool::Highlighter;
        }
        Ok(started)
    }

    /// Snap an active highlighter draft to an OCR text line segment and exact line height.
    pub fn snap_highlighter_line(
        &mut self,
        start: Point,
        end: Point,
        width: f32,
    ) -> Result<bool, EditError> {
        validate(start)?;
        validate(end)?;
        if !width.is_finite() || !(1.0..=999.0).contains(&width) {
            return Err(EditError::InvalidPoint);
        }
        let Some(draft) = self.draft.as_mut().filter(|s| s.tool == Tool::Highlighter) else {
            return Ok(false);
        };
        let points = [start, end];
        let next = if start == end {
            &points[..1]
        } else {
            &points[..]
        };
        if self.retained_points + next.len() > MAX_TOTAL_POINTS {
            return Err(EditError::BudgetExceeded);
        }
        if draft.points == next && draft.width == width {
            return Ok(false);
        }
        draft.points.clear();
        draft.points.extend_from_slice(next);
        draft.width = width;
        Ok(true)
    }

    pub fn begin_timed(&mut self, tool: Tool, point: Point, time: f64) -> Result<bool, EditError> {
        let started = self.begin(tool, point)?;
        if started && tool == Tool::Paintbrush {
            self.draft_motion = Some(crate::brush_dynamics::sample(point, time, None));
        }
        Ok(started)
    }

    /// raw_point retains presnap coordinates so Shift angle locking does not change speed estimates.
    pub fn extend_timed(
        &mut self,
        point: Point,
        straight: bool,
        time: f64,
        raw_point: Point,
    ) -> Result<bool, EditError> {
        validate(raw_point)?;
        let motion = self
            .draft
            .as_ref()
            .filter(|s| s.tool == Tool::Paintbrush)
            .map(|_| crate::brush_dynamics::sample(raw_point, time, self.draft_motion));
        let changed = self.extend_constrained(point, straight)?;
        if changed {
            if let Some(motion) = motion {
                let draft = self.draft.as_mut().unwrap();
                *draft.brush_weights.last_mut().unwrap() = motion.weight;
                self.draft_motion = Some(motion);
            }
        }
        Ok(changed)
    }
}

#[cfg(test)]
#[path = "editor_brush_glow_tests.rs"]
mod glow_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_highlighter_snap_preserves_single_point_and_width() {
        let mut editor = Editor::default();
        editor.retained_points = MAX_TOTAL_POINTS - 1;
        assert!(editor.begin(Tool::Highlighter, p(3., 4.)).unwrap());
        let width = editor.draft().unwrap().width;
        let revision = editor.revision();
        assert_eq!(
            editor.snap_highlighter_line(p(4., 6.), p(30., 6.), 12.),
            Err(EditError::BudgetExceeded)
        );
        assert_eq!(editor.draft().unwrap().points, [p(3., 4.)]);
        assert_eq!(editor.draft().unwrap().width, width);
        assert_eq!(editor.revision(), revision);
    }
    #[test]
    fn rejected_sample_does_not_advance_clock_or_weights() {
        let mut editor = Editor::default();
        editor
            .begin_timed(Tool::Paintbrush, Point::default(), 100.0)
            .unwrap();
        editor.retained_points = MAX_TOTAL_POINTS - 1;
        let point = Point { x: 10.0, y: 0.0 };
        assert_eq!(
            editor.extend_timed(point, false, 104.0, point),
            Err(EditError::BudgetExceeded)
        );
        assert_eq!(editor.draft_motion.unwrap().time, 100.0);
        assert_eq!(editor.draft().unwrap().brush_weights, vec![0.85]);
        assert_eq!(editor.draft().unwrap().points.len(), 1);
    }
    fn p(x: f32, y: f32) -> Point {
        Point { x, y }
    }
    #[test]
    fn accepted_motion_weights_survive_history_transform_and_snapshot() {
        let mut editor = Editor::default();
        editor
            .begin_timed(Tool::Paintbrush, p(0.0, 0.0), 100.0)
            .unwrap();
        assert!(!editor
            .extend_timed(p(0.2, 0.0), false, 101.0, p(0.2, 0.0))
            .unwrap());
        editor
            .extend_timed(p(30.0, 0.0), false, 104.0, p(30.0, 0.0))
            .unwrap();
        let expected = crate::brush_dynamics::sample(
            p(30.0, 0.0),
            104.0,
            Some(crate::brush_dynamics::sample(p(0.0, 0.0), 100.0, None)),
        )
        .weight;
        assert_eq!(editor.draft().unwrap().brush_weights, vec![0.85, expected]);
        editor.commit_smoothed(50.0);
        assert!(editor.draft_motion.is_none());
        let weights = editor.elements()[0].brush_weights.clone();
        let snapshot = editor.export_snapshot();
        editor.resize(0, 2.0).unwrap();
        assert_eq!(editor.elements()[0].brush_weights, weights);
        editor.undo();
        editor.undo();
        editor.redo();
        assert_eq!(editor.elements()[0].brush_weights, weights);
        editor.duplicate(0).unwrap();
        assert_eq!(editor.elements()[1].brush_weights, weights);
        assert_eq!(snapshot.elements()[0].brush_weights, weights);
    }
    #[test]
    fn straight_mode_keeps_weights_aligned_and_cancel_clears_clock() {
        let mut editor = Editor::default();
        editor
            .begin_timed(Tool::Paintbrush, p(0.0, 0.0), 0.0)
            .unwrap();
        for i in 1..5 {
            let point = p(i as f32 * 10.0, 5.0);
            editor
                .extend_timed(point, false, i as f64 * 16.0, point)
                .unwrap();
        }
        editor
            .extend_timed(p(50.0, 0.0), true, 80.0, p(50.0, 5.0))
            .unwrap();
        assert_eq!(editor.draft().unwrap().points.len(), 2);
        assert_eq!(editor.draft().unwrap().brush_weights.len(), 2);
        editor
            .extend_timed(p(60.0, 10.0), false, 96.0, p(60.0, 10.0))
            .unwrap();
        assert_eq!(editor.draft().unwrap().brush_weights.len(), 3);
        editor.cancel();
        assert!(editor.draft_motion.is_none());
    }

    #[test]
    fn snap_highlighter_line_commits_two_point_line_with_target_height() {
        let mut editor = Editor::default();
        assert!(editor.begin_brush_highlighter(p(10.0, 20.0)).unwrap());
        assert!(editor
            .snap_highlighter_line(p(16.0, 24.0), p(120.0, 24.0), 18.0)
            .unwrap());
        assert!(editor.commit());
        let s = &editor.elements()[0];
        assert_eq!(s.tool, Tool::Highlighter);
        assert_eq!(s.points, vec![p(16.0, 24.0), p(120.0, 24.0)]);
        assert_eq!(s.width, 18.0);
    }
}
