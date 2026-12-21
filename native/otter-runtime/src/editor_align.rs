//! Multi-object alignment, equal-gap distribution, and persistent annotation grouping.
//! Every mutation commits atomically via `Entry::replaced_many` so undo/redo is single-step.
use super::*;
use crate::group_bounds;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignOp {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
    DistributeH,
    DistributeV,
}

impl Editor {
    /// Align or distribute selected annotations atomically. Returns `Ok(false)` if already aligned.
    pub fn align_many(&mut self, indices: &[usize], op: AlignOp) -> Result<bool, EditError> {
        let min_len = match op {
            AlignOp::DistributeH | AlignOp::DistributeV => 3,
            _ => 2,
        };
        if indices.iter().any(|&i| i >= self.elements.len())
            || !indices.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(EditError::InvalidPoint);
        }
        if indices.len() < min_len || self.draft.is_some() {
            return Ok(false);
        }
        let mut boxes = Vec::with_capacity(indices.len());
        for &i in indices {
            let b = group_bounds::bounds(&self.elements[i]).ok_or(EditError::InvalidPoint)?;
            boxes.push((i, b));
        }
        let offsets = compute_offsets(&boxes, op);
        let non_zero: Vec<(usize, Point)> = offsets
            .into_iter()
            .filter(|(_, d)| d.x.abs() > 0.005 || d.y.abs() > 0.005)
            .collect();
        if non_zero.is_empty() {
            return Ok(false);
        }
        let extra: usize = non_zero
            .iter()
            .map(|(i, _)| self.elements[*i].points.len())
            .sum();
        if self.retained_points + extra > MAX_TOTAL_POINTS {
            return Err(EditError::BudgetExceeded);
        }
        for &(i, d) in &non_zero {
            validate(d)?;
            for &p in &self.elements[i].points {
                validate(Point {
                    x: p.x + d.x,
                    y: p.y + d.y,
                })?;
            }
        }
        let mut replacements = Vec::with_capacity(non_zero.len());
        for (i, d) in non_zero {
            let mut moved = self.elements[i].clone();
            moved.apply_valid_translation_preview(&self.elements[i], d);
            replacements.push((i, moved));
        }
        for (i, moved) in &mut replacements {
            std::mem::swap(moved, &mut self.elements[*i]);
        }
        self.retained_points += extra;
        self.retained_points -= self.history.record(Entry::replaced_many(replacements));
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }

    /// Assign a fresh shared `group_id` to all selected indices atomically.
    pub fn group_many(&mut self, indices: &[usize]) -> Result<Option<u64>, EditError> {
        if indices.iter().any(|&i| i >= self.elements.len())
            || !indices.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(EditError::InvalidPoint);
        }
        if indices.len() < 2 || self.draft.is_some() {
            return Ok(None);
        }
        if self.selection_is_grouped(indices) {
            return Ok(self.elements[indices[0]].group_id);
        }
        let next_id = self
            .elements
            .iter()
            .filter_map(|s| s.group_id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(EditError::BudgetExceeded)?;
        self.set_group_ids(indices, Some(next_id))?;
        Ok(Some(next_id))
    }

    /// Clear `group_id` on any grouped annotations within `indices` atomically.
    pub fn ungroup_many(&mut self, indices: &[usize]) -> Result<bool, EditError> {
        if indices.iter().any(|&i| i >= self.elements.len())
            || !indices.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(EditError::InvalidPoint);
        }
        if indices.is_empty() || self.draft.is_some() {
            return Ok(false);
        }
        let target: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&i| self.elements[i].group_id.is_some())
            .collect();
        if target.is_empty() {
            return Ok(false);
        }
        self.set_group_ids(&target, None)?;
        Ok(true)
    }

    fn set_group_ids(&mut self, indices: &[usize], group_id: Option<u64>) -> Result<(), EditError> {
        let extra: usize = indices.iter().map(|&i| self.elements[i].points.len()).sum();
        if self.retained_points + extra > MAX_TOTAL_POINTS {
            return Err(EditError::BudgetExceeded);
        }
        let mut replacements: Vec<_> = indices
            .iter()
            .map(|&i| {
                let mut cloned = self.elements[i].clone();
                cloned.group_id = group_id;
                (i, cloned)
            })
            .collect();
        for (i, next) in &mut replacements {
            std::mem::swap(next, &mut self.elements[*i]);
        }
        self.retained_points += extra;
        self.retained_points -= self.history.record(Entry::replaced_many(replacements));
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Return all sorted indices sharing `index`'s persistent `group_id` (only if >= 2 members).
    pub fn group_members(&self, index: usize) -> Option<Vec<usize>> {
        let gid = self.elements.get(index)?.group_id?;
        let members: Vec<usize> = self
            .elements
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (s.group_id == Some(gid)).then_some(i))
            .collect();
        (members.len() >= 2).then_some(members)
    }

    /// True when at least two annotations are selected and all share one non-empty `group_id`.
    pub fn selection_is_grouped(&self, indices: &[usize]) -> bool {
        if indices.len() < 2 {
            return false;
        }
        let Some(first) = self.elements.get(indices[0]).and_then(|s| s.group_id) else {
            return false;
        };
        indices
            .iter()
            .all(|&i| self.elements.get(i).and_then(|s| s.group_id) == Some(first))
    }

    pub(crate) fn restore_group_id(&mut self, group_id: u64) -> Result<(), EditError> {
        if group_id == 0 {
            return Err(EditError::InvalidPoint);
        }
        let stroke = self.elements.last_mut().ok_or(EditError::InvalidPoint)?;
        stroke.group_id = Some(group_id);
        Ok(())
    }
}

fn compute_offsets(boxes: &[(usize, group_bounds::Bounds)], op: AlignOp) -> Vec<(usize, Point)> {
    let min_x = boxes
        .iter()
        .map(|(_, b)| b.low.x)
        .fold(f32::INFINITY, f32::min);
    let max_x = boxes
        .iter()
        .map(|(_, b)| b.high.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = boxes
        .iter()
        .map(|(_, b)| b.low.y)
        .fold(f32::INFINITY, f32::min);
    let max_y = boxes
        .iter()
        .map(|(_, b)| b.high.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let mid_x = (min_x + max_x) * 0.5;
    let mid_y = (min_y + max_y) * 0.5;

    match op {
        AlignOp::Left => boxes
            .iter()
            .map(|&(i, b)| {
                (
                    i,
                    Point {
                        x: min_x - b.low.x,
                        y: 0.0,
                    },
                )
            })
            .collect(),
        AlignOp::CenterH => boxes
            .iter()
            .map(|&(i, b)| {
                (
                    i,
                    Point {
                        x: mid_x - b.center().x,
                        y: 0.0,
                    },
                )
            })
            .collect(),
        AlignOp::Right => boxes
            .iter()
            .map(|&(i, b)| {
                (
                    i,
                    Point {
                        x: max_x - b.high.x,
                        y: 0.0,
                    },
                )
            })
            .collect(),
        AlignOp::Top => boxes
            .iter()
            .map(|&(i, b)| {
                (
                    i,
                    Point {
                        x: 0.0,
                        y: min_y - b.low.y,
                    },
                )
            })
            .collect(),
        AlignOp::CenterV => boxes
            .iter()
            .map(|&(i, b)| {
                (
                    i,
                    Point {
                        x: 0.0,
                        y: mid_y - b.center().y,
                    },
                )
            })
            .collect(),
        AlignOp::Bottom => boxes
            .iter()
            .map(|&(i, b)| {
                (
                    i,
                    Point {
                        x: 0.0,
                        y: max_y - b.high.y,
                    },
                )
            })
            .collect(),
        AlignOp::DistributeH => distribute_axis(boxes, true),
        AlignOp::DistributeV => distribute_axis(boxes, false),
    }
}

fn distribute_axis(
    boxes: &[(usize, group_bounds::Bounds)],
    horizontal: bool,
) -> Vec<(usize, Point)> {
    let mut order: Vec<(usize, group_bounds::Bounds)> = boxes.to_vec();
    order.sort_by(|a, b| {
        let ca = if horizontal {
            a.1.center().x
        } else {
            a.1.center().y
        };
        let cb = if horizontal {
            b.1.center().x
        } else {
            b.1.center().y
        };
        ca.total_cmp(&cb).then_with(|| a.0.cmp(&b.0))
    });
    let n = order.len();
    let first = order[0].1;
    let last = order[n - 1].1;
    let span = if horizontal {
        last.high.x - first.low.x
    } else {
        last.high.y - first.low.y
    };
    let sum: f32 = order
        .iter()
        .map(|(_, b)| {
            if horizontal {
                b.high.x - b.low.x
            } else {
                b.high.y - b.low.y
            }
        })
        .sum();
    let mut out = Vec::with_capacity(n);
    if sum <= span {
        let gap = (span - sum) / (n - 1) as f32;
        let mut cursor = if horizontal { first.low.x } else { first.low.y };
        for (i, b) in order {
            let delta = if horizontal {
                Point {
                    x: cursor - b.low.x,
                    y: 0.0,
                }
            } else {
                Point {
                    x: 0.0,
                    y: cursor - b.low.y,
                }
            };
            let size = if horizontal {
                b.high.x - b.low.x
            } else {
                b.high.y - b.low.y
            };
            cursor += size + gap;
            out.push((i, delta));
        }
    } else {
        let c0 = if horizontal {
            first.center().x
        } else {
            first.center().y
        };
        let c1 = if horizontal {
            last.center().x
        } else {
            last.center().y
        };
        for (pos, (i, b)) in order.into_iter().enumerate() {
            let target = c0 + (c1 - c0) * (pos as f32 / (n - 1) as f32);
            let delta = if horizontal {
                Point {
                    x: target - b.center().x,
                    y: 0.0,
                }
            } else {
                Point {
                    x: 0.0,
                    y: target - b.center().y,
                }
            };
            out.push((i, delta));
        }
    }
    out.sort_by_key(|(i, _)| *i);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_editor(rects: &[(f32, f32, f32, f32)]) -> Editor {
        let mut editor = Editor::default();
        for &(x0, y0, x1, y1) in rects {
            editor
                .begin(Tool::Rectangle, Point { x: x0, y: y0 })
                .unwrap();
            editor.extend(Point { x: x1, y: y1 }).unwrap();
            assert!(editor.commit());
        }
        editor
    }

    #[test]
    fn batch_movement_keeps_crop_relative_to_the_object_through_history() {
        for align in [false, true] {
            let mut editor = rect_editor(&[(10., 10., 30., 30.), (50., 50., 70., 70.)]);
            let clip = crate::crop_geometry::Rect {
                x: 55.,
                y: 55.,
                width: 10.,
                height: 10.,
            };
            editor.elements[1].set_visual_clip(clip).unwrap();
            if align {
                assert!(editor.align_many(&[0, 1], AlignOp::Top).unwrap());
            } else {
                assert!(editor
                    .translate_many(&[0, 1], Point { x: 5., y: -20. })
                    .unwrap());
            }
            let moved = &editor.elements[1];
            let expected = crate::crop_geometry::Rect {
                x: f64::from(moved.points[0].x) + 5.,
                y: f64::from(moved.points[0].y) + 5.,
                ..clip
            };
            assert_ne!(expected, clip);
            assert_eq!(moved.visual_clip(), Some(expected), "align={align}");
            assert!(editor.undo());
            assert_eq!(editor.elements[1].visual_clip(), Some(clip));
            assert!(editor.redo());
            assert_eq!(editor.elements[1].visual_clip(), Some(expected));
        }
    }

    #[test]
    fn duplicating_one_member_does_not_expand_the_original_group() {
        let mut editor = rect_editor(&[(10., 10., 30., 30.), (50., 50., 70., 70.)]);
        editor.group_many(&[0, 1]).unwrap().unwrap();
        let copy = editor.duplicate(0).unwrap().unwrap();
        assert_eq!(editor.group_members(copy), None);
        assert_eq!(editor.group_members(0), Some(vec![0, 1]));
        assert!(editor.undo());
        assert_eq!(editor.elements().len(), 2);
    }

    #[test]
    fn align_left_center_right_and_distribute_commit_atomically() {
        let mut editor = rect_editor(&[
            (10.0, 10.0, 30.0, 30.0),
            (40.0, 20.0, 60.0, 50.0),
            (110.0, 5.0, 130.0, 25.0),
        ]);
        let rev = editor.revision();
        assert!(editor.align_many(&[0, 1, 2], AlignOp::DistributeH).unwrap());
        assert_eq!(editor.revision(), rev + 1);
        // Span 10..130 = 120, sum widths = 60, equal gap = 30 -> middle box lands at 60..80.
        assert!((editor.elements()[1].points[0].x - 60.0).abs() < 0.01);
        assert!(editor.undo());
        assert!((editor.elements()[1].points[0].x - 40.0).abs() < 0.01);

        assert!(editor.align_many(&[0, 1, 2], AlignOp::Top).unwrap());
        assert!((editor.elements()[0].points[0].y - 5.0).abs() < 0.01);
        assert!((editor.elements()[1].points[0].y - 5.0).abs() < 0.01);
        assert!(!editor.align_many(&[0, 1, 2], AlignOp::Top).unwrap());
    }

    #[test]
    fn group_and_ungroup_are_atomic_and_track_members() {
        let mut editor = rect_editor(&[
            (0.0, 0.0, 20.0, 20.0),
            (30.0, 0.0, 50.0, 20.0),
            (60.0, 0.0, 80.0, 20.0),
        ]);
        let gid = editor.group_many(&[0, 2]).unwrap().unwrap();
        assert!(gid >= 1);
        assert!(editor.selection_is_grouped(&[0, 2]));
        assert_eq!(editor.group_members(0), Some(vec![0, 2]));
        assert_eq!(editor.group_members(1), None);
        assert!(editor.ungroup_many(&[0, 2]).unwrap());
        assert!(!editor.selection_is_grouped(&[0, 2]));
        assert!(editor.undo());
        assert!(editor.selection_is_grouped(&[0, 2]));
        assert!(editor.undo());
        assert_eq!(editor.group_members(0), None);
    }
}
