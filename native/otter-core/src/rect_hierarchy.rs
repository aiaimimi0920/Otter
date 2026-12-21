//! Geometry-only hover selection. The original top-level hit is authoritative;
//! untrusted provider rectangles cannot extend the selection beyond it.
pub type Rect = [i32; 4];
pub const MAX_DEPTH: usize = 16;

pub fn hit([l, t, r, b]: Rect, [x, y]: [i32; 2]) -> bool {
    l <= x && x < r && t <= y && y < b
}

fn encloses(outer: Rect, inner: Rect) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && inner[2] <= outer[2] && inner[3] <= outer[3]
}

fn substantial([l, t, r, b]: Rect) -> bool {
    i64::from(r) - i64::from(l) >= 8 && i64::from(b) - i64::from(t) >= 8
}

fn near_duplicate(a: Rect, b: Rect) -> bool {
    (i64::from(a[0]) - i64::from(b[0])).abs() <= 2
        && (i64::from(a[1]) - i64::from(b[1])).abs() <= 2
        && (i64::from(a[2]) - i64::from(b[2])).abs() <= 2
        && (i64::from(a[3]) - i64::from(b[3])).abs() <= 2
}

#[derive(Debug)]
pub struct Hierarchy {
    // Smallest first, ending at the exact top-level fallback, not the UIA root.
    chain: Vec<Rect>,
    cursor: usize,
    remainder: i32,
}

impl Hierarchy {
    pub fn new(root: Rect, point: [i32; 2], leaf_first: &[Rect]) -> Option<Self> {
        if !hit(root, point) {
            return None;
        }
        let mut chain = Vec::with_capacity(MAX_DEPTH + 1);
        if leaf_first.len() <= MAX_DEPTH {
            for &candidate in leaf_first {
                if candidate != root
                    && !near_duplicate(candidate, root)
                    && substantial(candidate)
                    && encloses(root, candidate)
                    && hit(candidate, point)
                    && chain.last().is_none_or(|&prev| {
                        prev != candidate
                            && !near_duplicate(prev, candidate)
                            && encloses(candidate, prev)
                    })
                {
                    chain.push(candidate);
                }
            }
        }
        chain.push(root);
        Some(Self {
            chain,
            cursor: 0,
            remainder: 0,
        })
    }

    pub fn selected(&self) -> Rect {
        self.chain[self.cursor]
    }

    pub fn root(&self) -> Rect {
        *self.chain.last().expect("hierarchy always ends at root")
    }

    /// Keep a recognized control (not an initial window fallback) while the
    /// pointer is inside it. Discard old siblings before allowing wheel input.
    pub fn retain_at(&mut self, point: [i32; 2]) -> bool {
        let current = self.selected();
        if !self.recognizes(point) {
            return false;
        }
        self.chain.retain(|r| hit(*r, point));
        self.cursor = self.chain.iter().position(|r| *r == current).unwrap();
        true
    }
    pub fn recognizes(&self, point: [i32; 2]) -> bool {
        self.cursor + 1 < self.chain.len() && hit(self.selected(), point)
    }

    pub fn refines(&self, current: Rect) -> bool {
        self.chain.len() > 1 && self.selected() != current && encloses(current, self.selected())
    }

    /// One Windows wheel detent is 120 units. Precision devices may deliver
    /// several fractional deltas; do not turn each fragment into a full step.
    pub fn wheel(&mut self, delta: i16) -> Rect {
        let total = self.remainder + i32::from(delta);
        self.remainder = total % 120;
        self.cursor =
            (self.cursor as i32 + total / 120).clamp(0, self.chain.len() as i32 - 1) as usize;
        self.selected()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROOT: Rect = [-100, -50, 400, 350];
    const PANEL: Rect = [-90, -20, 50, 80];
    const BUTTON: Rect = [-24, -10, -16, -2];
    const POINT: [i32; 2] = [-20, -6];

    #[test]
    fn sticky_control_rejects_jitter_parent_and_crossing_but_accepts_nested_until_exit() {
        let mut current = Hierarchy::new(ROOT, POINT, &[PANEL]).unwrap();
        assert_eq!(current.root(), ROOT);
        assert!(current.retain_at(POINT));
        for reply in [&[][..], &[ROOT], &[PANEL], &[[-95, -25, -10, 5]]] {
            assert!(!Hierarchy::new(ROOT, POINT, reply).unwrap().refines(PANEL));
        }
        let mut child = Hierarchy::new(ROOT, POINT, &[BUTTON, PANEL]).unwrap();
        assert!(child.refines(PANEL));
        assert_eq!(child.wheel(120), PANEL);
        assert!(child.retain_at([0, 0]));
        assert_eq!(
            child.wheel(-120),
            PANEL,
            "retired button must not be reselected"
        );
        assert!(!current.retain_at([50, 0]));
    }

    #[test]
    fn wheel_moves_one_level_with_fractional_delta_and_clamps() {
        let mut tree = Hierarchy::new(ROOT, POINT, &[BUTTON, BUTTON, PANEL, ROOT]).unwrap();
        assert_eq!(tree.selected(), BUTTON);
        for (delta, expected) in [
            (60, BUTTON),
            (60, PANEL),
            (120, ROOT),
            (120, ROOT),
            (-120, PANEL),
            (-120, BUTTON),
            (-120, BUTTON),
        ] {
            assert_eq!(tree.wheel(delta), expected, "delta={delta}");
        }
    }

    #[test]
    fn malformed_crossing_tiny_and_off_point_rectangles_do_not_escape_root() {
        let candidates = [
            [-20, -6, -13, 2],
            [-24, -10, -16, -3],
            [-24, -10, -20, -2],
            [10, 10, 0, 0],
            BUTTON,
            [-21, -20, 80, 90],
            [i32::MIN, i32::MIN, i32::MAX, i32::MAX],
            PANEL,
        ];
        let mut tree = Hierarchy::new(ROOT, POINT, &candidates).unwrap();
        assert_eq!(tree.selected(), BUTTON);
        assert_eq!(tree.wheel(120), PANEL);
        assert_eq!(tree.wheel(120), ROOT);
        assert!(Hierarchy::new(ROOT, [400, 10], &[]).is_none());
        assert!(Hierarchy::new(ROOT, [0, 350], &[]).is_none());
    }

    #[test]
    fn missing_or_oversized_provider_chain_keeps_even_a_small_top_level_hit() {
        for candidates in [&[][..], &[BUTTON; MAX_DEPTH + 1][..]] {
            let mut tree = Hierarchy::new(ROOT, POINT, candidates).unwrap();
            assert_eq!(tree.selected(), ROOT);
            assert_eq!(tree.wheel(i16::MAX), ROOT);
            assert_eq!(tree.wheel(i16::MIN), ROOT);
        }
        let tiny = [0, 0, 2, 3];
        assert_eq!(Hierarchy::new(tiny, [0, 0], &[]).unwrap().selected(), tiny);
    }

    #[test]
    fn near_duplicate_wrapper_rects_collapse_for_crisp_wheel_stepping() {
        let wrappers = [
            BUTTON,
            [-25, -11, -15, -1], // 1px wrapper around BUTTON
            PANEL,
            [-91, -21, 51, 81],   // 1px wrapper around PANEL
            [-99, -49, 399, 349], // 1px wrapper inside ROOT
        ];
        let mut tree = Hierarchy::new(ROOT, POINT, &wrappers).unwrap();
        assert_eq!(tree.selected(), BUTTON);
        assert_eq!(tree.wheel(120), PANEL);
        assert_eq!(tree.wheel(120), ROOT);
    }
}
