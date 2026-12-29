//! Zoom track edits are speculative until mouse-up. Never truncate a neighboring clip.
use super::*;

const MIN_MS: u32 = 200;

#[derive(Clone, Copy)]
enum Target {
    Gap(u32),
    Body(usize),
    Edge(usize, bool),
}

#[derive(Clone, Copy)]
pub(in crate::desktop::record_entry::export_dialog) struct ZoomDrag {
    press: i32,
    pub(super) x: i32,
    span: [u32; 2],
    target: Target,
}

impl ZoomDrag {
    pub(super) unsafe fn begin(bar: HWND, s: &State, x: i32, span: [u32; 2]) -> Self {
        let axis = seek::Axis::new(bar, s.preview.duration);
        let hot = modal_shell::px(bar, 5) as u32;
        let ms = axis.ms(x);
        let plan = *s.zoom.borrow();
        let mut target = Target::Gap(ms);
        for (i, seg) in plan.segments().iter().enumerate() {
            let left = axis.px(seg.start_ms);
            let right = axis.px(seg.end_ms);
            let (a, b) = (x.abs_diff(left), x.abs_diff(right));
            if a.min(b) <= hot {
                target = Target::Edge(i, b < a);
                break;
            }
            if (left..right).contains(&x) {
                target = Target::Body(i);
                break;
            }
        }
        Self {
            press: x,
            x,
            span,
            target,
        }
    }

    pub(super) unsafe fn preview(self, bar: HWND, s: &State) -> (ZoomPlan, Option<usize>) {
        let mut plan = *s.zoom.borrow();
        let [a, b] = self.span;
        let duration = s.preview.duration;
        let sel = match self.target {
            Target::Body(i) => Some(i),
            Target::Edge(i, end) => {
                let Some(seg) = plan.segments().get(i).copied() else {
                    return (plan, None);
                };
                let old = if end { seg.end_ms } else { seg.start_ms };
                let ms = segments_ui::dragged_edge_ms(bar, duration, self.press, self.x, old);
                if old != ms {
                    if end {
                        let min = a.max(seg.start_ms.saturating_add(MIN_MS));
                        let max = plan
                            .segments()
                            .get(i + 1)
                            .map_or(b, |next| b.min(next.start_ms));
                        if min <= max {
                            plan.resize(i, seg.start_ms, ms.clamp(min, max));
                        }
                    } else {
                        let min = plan.segments()[..i]
                            .last()
                            .map_or(a, |prev| a.max(prev.end_ms));
                        let max = b.min(seg.end_ms.saturating_sub(MIN_MS));
                        if min <= max && seg.end_ms >= MIN_MS {
                            plan.resize(i, ms.clamp(min, max), seg.end_ms);
                        }
                    }
                }
                Some(i)
            }
            Target::Gap(anchor) => {
                if self.press.abs_diff(self.x) < modal_shell::px(bar, 4) as u32
                    || anchor < a
                    || anchor > b
                    || plan.hit(anchor).is_some()
                {
                    return (plan, None);
                }
                let mut cursor = seek::Axis::new(bar, duration).ms(self.x).clamp(a, b);
                for seg in plan.segments() {
                    if seg.end_ms <= anchor {
                        cursor = cursor.max(seg.end_ms);
                    }
                    if seg.start_ms >= anchor {
                        cursor = cursor.min(seg.start_ms);
                    }
                }
                if anchor.abs_diff(cursor) < MIN_MS {
                    return (plan, None);
                }
                plan.insert(ZoomSegment {
                    start_ms: anchor.min(cursor),
                    end_ms: anchor.max(cursor),
                    scale: s.default_zoom_scale.get().as_f32(),
                    ..ZoomSegment::ZERO
                })
            }
        };
        (plan, sel)
    }

    pub(super) unsafe fn scrubbing(self, bar: HWND) -> bool {
        matches!(self.target, Target::Body(_))
            && self.press.abs_diff(self.x) >= modal_shell::px(bar, 4) as u32
    }

    pub(super) unsafe fn finish(self, bar: HWND, s: &State) {
        let (plan, sel) = self.preview(bar, s);
        let t = match sel.and_then(|i| plan.segments().get(i)) {
            Some(seg) if !self.scrubbing(bar) => u32::midpoint(seg.start_ms, seg.end_ms),
            _ => seek::Axis::new(bar, s.preview.duration).ms(self.x),
        };
        *s.zoom.borrow_mut() = plan;
        s.selected_zoom.set(sel);
        s.focus.set(ScrubFocus::Playhead(
            t.clamp(self.span[0], self.span[1] - 1),
        ));
    }
}
