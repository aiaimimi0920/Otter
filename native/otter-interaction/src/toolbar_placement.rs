//! Physical-pixel placement for the pin, Live, recording and whiteboard toolbars.
//! The host supplies measured rectangles and time, and applies the result to HWNDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

// Prefer the entire toolbar stack above, then below. Keep at least the
// primary row visible when the work area cannot accommodate both rows.
pub fn anchored_stack(
    anchor: Bounds,
    work: Bounds,
    width: i32,
    height: i32,
    secondary: i32,
    margin: i32,
    overhang: i32,
) -> Bounds {
    let left = (anchor.left - overhang).clamp(work.left, (work.right - width).max(work.left));
    let above = anchor.top - height;
    let top = if secondary > 0 {
        if above - secondary >= work.top + margin {
            above
        } else if anchor.bottom + secondary + height <= work.bottom
            && anchor.bottom >= work.top + margin
        {
            anchor.bottom + secondary
        } else if above >= work.top {
            above
        } else if anchor.bottom + height <= work.bottom {
            anchor.bottom
        } else {
            work.top
        }
    } else if above >= work.top {
        above
    } else if anchor.bottom + height <= work.bottom {
        anchor.bottom
    } else {
        work.top
    };
    Bounds {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

const COLLAPSE_DELAY_MS: u64 = 420;
const EDGE_SNAP_DIP: i32 = 16;

fn dip(value: i32, dpi: u32) -> i32 {
    ((i64::from(value) * i64::from(dpi.max(96)) + 48) / 96) as i32
}

pub fn snap_distance(dpi: u32) -> i32 {
    dip(EDGE_SNAP_DIP, dpi)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub struct EdgeSnapState {
    pub origin: Point,
    pub edge: Option<DockEdge>,
    pub collapsed: bool,
    leave_since: Option<u64>,
}

impl Default for EdgeSnapState {
    fn default() -> Self {
        Self {
            origin: Point { x: 0, y: 0 },
            edge: Some(DockEdge::Top),
            collapsed: false,
            leave_since: None,
        }
    }
}

impl EdgeSnapState {
    /// Center inside the work area. Screen whiteboards start free at 14 DIP,
    /// inside the 16 DIP drag magnet; only a real drag may dock one.
    pub fn place_screen(
        &mut self,
        bounds: Bounds,
        work: Bounds,
        monitor: Bounds,
        [w, h]: [i32; 2],
        dpi: u32,
        start_free: bool,
    ) -> Point {
        let x = (bounds.left + (bounds.right - bounds.left - w) / 2)
            .clamp(work.left, (work.right - w).max(work.left));
        let y = bounds.top.max(work.top);
        if !start_free {
            return self.snap_in_bounds(monitor, x, y, w, h, snap_distance(dpi));
        }
        self.edge = None;
        self.clear_leave();
        self.origin = Point {
            x,
            y: (y + dip(14, dpi)).min((work.bottom - h).max(work.top)),
        };
        self.origin
    }

    /// An owner-following bar stays at its work-area placement. Only the
    /// collapsed tab is pinned to the physical monitor edge.
    pub fn track_anchored(&mut self, monitor: Bounds, bounds: Bounds, snap_px: i32) {
        self.snap_in_bounds(
            monitor,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            snap_px,
        );
        self.origin = Point {
            x: bounds.left,
            y: bounds.top,
        };
    }

    pub fn snap_in_bounds(
        &mut self,
        monitor: Bounds,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        snap_px: i32,
    ) -> Point {
        let mut nx = x.clamp(monitor.left, (monitor.right - w).max(monitor.left));
        let mut ny = y.clamp(monitor.top, (monitor.bottom - h).max(monitor.top));
        self.edge = if ny <= monitor.top + snap_px {
            ny = monitor.top;
            Some(DockEdge::Top)
        } else if ny + h >= monitor.bottom - snap_px {
            ny = (monitor.bottom - h).max(monitor.top);
            Some(DockEdge::Bottom)
        } else if nx <= monitor.left + snap_px {
            nx = monitor.left;
            Some(DockEdge::Left)
        } else if nx + w >= monitor.right - snap_px {
            nx = (monitor.right - w).max(monitor.left);
            Some(DockEdge::Right)
        } else {
            None
        };
        self.origin = Point { x: nx, y: ny };
        self.origin
    }

    pub fn collapsed_rect(&self, monitor: Bounds, bar_w: i32, bar_h: i32, scale: f32) -> Bounds {
        let thick = (10.0 * scale).round().max(8.0) as i32;
        let long = (92.0 * scale).round().max(64.0) as i32;
        match self.edge.unwrap_or(DockEdge::Top) {
            DockEdge::Top => {
                let cx = (self.origin.x + bar_w / 2).clamp(
                    monitor.left + long / 2,
                    (monitor.right - long / 2).max(monitor.left + long / 2),
                );
                Bounds {
                    left: cx - long / 2,
                    top: monitor.top,
                    right: cx + long / 2,
                    bottom: monitor.top + thick,
                }
            }
            DockEdge::Bottom => {
                let cx = (self.origin.x + bar_w / 2).clamp(
                    monitor.left + long / 2,
                    (monitor.right - long / 2).max(monitor.left + long / 2),
                );
                Bounds {
                    left: cx - long / 2,
                    top: monitor.bottom - thick,
                    right: cx + long / 2,
                    bottom: monitor.bottom,
                }
            }
            DockEdge::Left => {
                let cy = (self.origin.y + bar_h / 2).clamp(
                    monitor.top + long / 2,
                    (monitor.bottom - long / 2).max(monitor.top + long / 2),
                );
                Bounds {
                    left: monitor.left,
                    top: cy - long / 2,
                    right: monitor.left + thick,
                    bottom: cy + long / 2,
                }
            }
            DockEdge::Right => {
                let cy = (self.origin.y + bar_h / 2).clamp(
                    monitor.top + long / 2,
                    (monitor.bottom - long / 2).max(monitor.top + long / 2),
                );
                Bounds {
                    left: monitor.right - thick,
                    top: cy - long / 2,
                    right: monitor.right,
                    bottom: cy + long / 2,
                }
            }
        }
    }

    pub fn mark_leave(&mut self, now_ms: u64) {
        if self.edge.is_some() && !self.collapsed && self.leave_since.is_none() {
            self.leave_since = Some(now_ms);
        }
    }

    pub fn clear_leave(&mut self) {
        self.leave_since = None;
    }

    pub fn tick_collapse(&mut self, now_ms: u64) -> bool {
        if let Some(since) = self.leave_since {
            if self.edge.is_some()
                && !self.collapsed
                && now_ms.saturating_sub(since) >= COLLAPSE_DELAY_MS
            {
                self.collapsed = true;
                self.leave_since = None;
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
#[path = "toolbar_placement_tests.rs"]
mod tests;
