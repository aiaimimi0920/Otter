//! Orthogonal boolean multi-region engine: Y-slab evaluation, edge-hidden contours, and bounded history.
#[path = "capture_boolean_ops.rs"]
mod ops;
use ops::clip_rect;
pub use ops::{
    apply_mask_bgra, apply_mask_bgra_cancellable, gap_rows, resize_outer, translate_steps,
};

pub const MAX_STEPS: usize = 256;
pub const MAX_UNDO: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BooleanOp {
    Union,
    Subtract,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GapFill {
    #[default]
    Transparent,
    White,
    DarkSlate,
}
impl GapFill {
    pub fn next(self) -> Self {
        [Self::Transparent, Self::White, Self::DarkSlate][(self as usize + 1) % 3]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub op: BooleanOp,
    pub rect: [i32; 4],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvaluatedRegion {
    pub spans: Vec<[i32; 4]>,
    pub outer_bounds: Option<[i32; 4]>,
    pub contour_edges: Vec<[i32; 4]>,
}
impl EvaluatedRegion {
    pub fn is_non_rectangular(&self) -> bool {
        self.outer_bounds.is_some_and(|b| self.spans != [b])
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.spans
            .iter()
            .any(|&[l, t, r, b]| x >= l && x < r && y >= t && y < b)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BooleanRegion {
    pub limit: [i32; 2],
    steps: Vec<Step>,
    undo_stack: Vec<Vec<Step>>,
}
impl BooleanRegion {
    pub fn new(limit: [i32; 2]) -> Self {
        Self {
            limit: limit.map(|v| v.max(0)),
            steps: Vec::new(),
            undo_stack: Vec::new(),
        }
    }
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
    pub fn push_step(&mut self, step: Step) -> bool {
        let Some(rect) = clip_rect(step.rect, self.limit) else {
            return false;
        };
        if self.steps.len() >= MAX_STEPS {
            return false;
        }
        self.push_undo(self.steps.clone());
        self.steps.push(Step { op: step.op, rect });
        true
    }
    pub fn undo(&mut self) -> bool {
        self.undo_stack.pop().is_some_and(|prev| {
            self.steps = prev;
            true
        })
    }
    pub fn replace_steps(&mut self, mut next: Vec<Step>, undo_from: Option<Vec<Step>>) {
        next.truncate(MAX_STEPS);
        if let Some(before) = undo_from.filter(|b| *b != next) {
            self.push_undo(before);
        }
        self.steps = next;
    }
    fn push_undo(&mut self, before: Vec<Step>) {
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(before);
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.steps
            .iter()
            .rev()
            .find(|s| x >= s.rect[0] && x < s.rect[2] && y >= s.rect[1] && y < s.rect[3])
            .is_some_and(|s| {
                x >= 0
                    && y >= 0
                    && x < self.limit[0]
                    && y < self.limit[1]
                    && s.op == BooleanOp::Union
            })
    }
    pub fn smart_alt_op(&self, x: i32, y: i32) -> BooleanOp {
        if self.contains(x, y) {
            BooleanOp::Subtract
        } else {
            BooleanOp::Union
        }
    }
    pub fn evaluate(&self, draft: Option<Step>) -> EvaluatedRegion {
        evaluate_steps(&self.steps, self.limit, draft)
    }
}

pub fn evaluate_steps(steps: &[Step], limit: [i32; 2], draft: Option<Step>) -> EvaluatedRegion {
    Occupancy::build(steps, limit, draft).evaluate()
}

struct Occupancy {
    xs: Vec<i32>,
    ys: Vec<i32>,
    grid: Vec<bool>,
}

impl Occupancy {
    fn build(steps: &[Step], limit: [i32; 2], draft: Option<Step>) -> Self {
        let active: Vec<Step> = steps
            .iter()
            .copied()
            .chain(draft)
            .filter_map(|s| clip_rect(s.rect, limit).map(|rect| Step { op: s.op, rect }))
            .collect();
        let (mut xs, mut ys): (Vec<i32>, Vec<i32>) = active
            .iter()
            .flat_map(|s| [(s.rect[0], s.rect[1]), (s.rect[2], s.rect[3])])
            .unzip();
        for v in [&mut xs, &mut ys] {
            crate::sort::i32s(v);
            v.dedup();
        }
        let (cols, rows) = (xs.len().saturating_sub(1), ys.len().saturating_sub(1));
        let mut grid = vec![false; rows * cols];
        for s in &active {
            let [c0, c1] = [0, 2].map(|i| xs.binary_search(&s.rect[i]).unwrap());
            let [r0, r1] = [1, 3].map(|i| ys.binary_search(&s.rect[i]).unwrap());
            grid[r0 * cols..r1 * cols]
                .chunks_exact_mut(cols)
                .for_each(|row| row[c0..c1].fill(s.op == BooleanOp::Union));
        }
        Self { xs, ys, grid }
    }

    fn evaluate(self) -> EvaluatedRegion {
        let Self { xs, ys, grid } = self;
        let (cols, rows) = (xs.len().saturating_sub(1), ys.len().saturating_sub(1));
        if grid.is_empty() {
            return EvaluatedRegion::default();
        }
        let mut spans: Vec<[i32; 4]> = Vec::new();
        let mut previous = Vec::<(usize, usize, usize)>::new();
        let mut current = Vec::new();
        for (r, row) in grid.chunks_exact(cols).enumerate() {
            let (mut c, mut p) = (0, 0);
            while let Some(off) = row[c..].iter().position(|&on| on) {
                let c0 = c + off;
                c = c0 + row[c0..].iter().position(|&on| !on).unwrap_or(cols - c0);
                let (x0, x1) = (xs[c0], xs[c]);
                while previous.get(p).is_some_and(|&(l, _, _)| l < c0) {
                    p += 1;
                }
                let idx = match previous.get(p) {
                    Some(&(l, right, idx)) if (l, right) == (c0, c) => {
                        spans[idx][3] = ys[r + 1];
                        idx
                    }
                    _ => {
                        spans.push([x0, ys[r], x1, ys[r + 1]]);
                        spans.len() - 1
                    }
                };
                current.push((c0, c, idx));
            }
            std::mem::swap(&mut previous, &mut current);
            current.clear();
        }
        let outer_bounds = spans.first().map(|&a| {
            spans.iter().fold(a, |a, s| {
                [
                    a[0].min(s[0]),
                    a[1].min(s[1]),
                    a[2].max(s[2]),
                    a[3].max(s[3]),
                ]
            })
        });
        let mut contour_edges = Vec::new();
        let on = |r: usize, c: usize| r < rows && c < cols && grid[r * cols + c];
        let sign = |h: bool, i: usize, k: usize| {
            let (r, c) = if h { (i, k) } else { (k, i) };
            on(r, c) as i8 - on(r.wrapping_sub(h as usize), c.wrapping_sub(!h as usize)) as i8
        };
        for (horiz, outer, inner) in [(true, rows, cols), (false, cols, rows)] {
            for i in 0..=outer {
                let mut j = 0;
                while j < inner {
                    let (d, s) = (sign(horiz, i, j), j);
                    while j < inner && sign(horiz, i, j) == d {
                        j += 1;
                    }
                    if d != 0 {
                        let e = if horiz {
                            [xs[s], ys[i], xs[j], ys[i]]
                        } else {
                            [xs[i], ys[s], xs[i], ys[j]]
                        };
                        contour_edges.push(e);
                    }
                }
            }
        }
        EvaluatedRegion {
            spans,
            outer_bounds,
            contour_edges,
        }
    }
}

#[cfg(test)]
#[path = "capture_boolean_region_tests.rs"]
mod tests;
