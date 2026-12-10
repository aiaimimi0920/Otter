//! A personal preset changes only selected annotations, in one undo step.
use super::*;

impl Editor {
    pub fn apply_style_preset_batch<E>(
        &mut self,
        indices: &[usize],
        model_error: impl Fn(EditError) -> E,
        mut edit: impl FnMut(&Stroke, &mut Stroke) -> Result<bool, E>,
    ) -> Result<bool, E> {
        if self.draft.is_some() || indices.is_empty() {
            return Ok(false);
        }
        if !indices.windows(2).all(|p| p[0] < p[1])
            || indices.last().is_some_and(|&i| i >= self.elements.len())
        {
            return Err(model_error(EditError::InvalidPoint));
        }
        let mut replacements = Vec::new();
        let mut extra = 0;
        for &i in indices {
            let original = &self.elements[i];
            let mut candidate = original.clone();
            if !edit(original, &mut candidate)? {
                continue;
            }
            if candidate.points.len() != original.points.len()
                || candidate.annotation_id != original.annotation_id
                || (candidate.tool != original.tool
                    && !(matches!(candidate.tool, Tool::Line | Tool::Arrow)
                        && matches!(original.tool, Tool::Line | Tool::Arrow)))
            {
                return Err(model_error(EditError::InvalidPoint));
            }
            for &p in &candidate.points {
                validate(p).map_err(&model_error)?;
            }
            extra += candidate.points.len();
            if self.retained_points + extra > MAX_TOTAL_POINTS {
                return Err(model_error(EditError::BudgetExceeded));
            }
            replacements.push((i, candidate));
        }
        if replacements.is_empty() {
            return Ok(false);
        }
        for (i, candidate) in &mut replacements {
            std::mem::swap(&mut self.elements[*i], candidate);
        }
        self.retained_points += extra;
        self.retained_points -= self.history.record(Entry::replaced_many(replacements));
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn document() -> Editor {
        let mut e = Editor::default();
        for tool in [Tool::Rectangle, Tool::Brush, Tool::Ellipse] {
            e.begin(tool, Point { x: 10., y: 10. }).unwrap();
            e.extend(Point { x: 26., y: 30. }).unwrap();
            assert!(e.commit());
        }
        e
    }
    #[test]
    fn style_preset_batch_is_one_undo_and_keeps_annotation_ids() {
        let mut e = document();
        let ids: Vec<_> = e.elements.iter().map(|s| s.annotation_id.clone()).collect();
        let before = e.revision();
        assert!(e
            .apply_style_preset_batch(
                &[0, 2],
                |e| e,
                |_, s| {
                    s.width = 14.;
                    Ok(true)
                }
            )
            .unwrap());
        assert_eq!(e.revision(), before + 1);
        let widths = |e: &Editor| e.elements.iter().map(|s| s.width).collect::<Vec<_>>();
        assert_eq!(widths(&e), [14., 3., 14.]);
        assert!(e.undo());
        assert_eq!(widths(&e), [3., 3., 3.]);
        assert!(e.redo());
        assert_eq!(widths(&e), [14., 3., 14.]);
        assert!(e.elements.iter().map(|s| &s.annotation_id).eq(ids.iter()));
    }
    #[test]
    fn invalid_last_candidate_keeps_first_candidate_and_redo() {
        let mut e = document();
        assert!(e.undo());
        let revision = e.revision();
        assert_eq!(
            e.apply_style_preset_batch(
                &[0, 1],
                |e| e,
                |old, s| {
                    if old.tool == Tool::Brush {
                        s.points[0].x = f32::NAN;
                    }
                    s.width = 14.;
                    Ok(true)
                }
            ),
            Err(EditError::InvalidPoint)
        );
        assert_eq!(e.elements[0].width, 3.);
        assert_eq!(e.revision(), revision);
        assert!(e.redo());
    }
    #[test]
    fn invalid_indices_never_call_the_editor() {
        let mut e = document();
        for indices in [[1, 1], [2, 0], [0, 3]] {
            assert_eq!(
                e.apply_style_preset_batch(&indices, |e| e, |_, _| unreachable!()),
                Err(EditError::InvalidPoint)
            );
        }
    }
}
