//! Timeline segment selection, idle auto-detection, button commands,
//! plan summary formatting, and pointer hit-testing/drag editing.
use super::*;
use layout::{
    ID_FORMAT_APNG, ID_SEG_2X, ID_SEG_4X, ID_SEG_8X, ID_SEG_AUTO_IDLE, ID_SEG_CLEAR_SPEED,
    ID_SEG_CUT, ID_SEG_DELETE_SPEED,
};
use otter_core::record_timeline_edits::{SegmentOp, MIN_SEG_MS};
use player::{set_scrub_ms, ScrubFocus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TimelineDrag {
    Trim(bool, i32, u32),
    SegEdge {
        index: usize,
        is_end: bool,
        press_x: i32,
        original_ms: u32,
        preview_ms: u32,
    },
    NewSeg(i32, u32, u32, bool),
    SegClick(usize, i32),
}

pub(super) const UI_FORMATS: [(u16, Format); 4] = [
    (22, Format::Mp4),
    (ID_FORMAT_APNG, Format::Apng),
    (20, Format::Webp),
    (21, Format::Gif),
];
pub(super) const SEG_OPS: [(u16, SegmentOp); 4] = [
    (ID_SEG_2X, SegmentOp::Speed2x),
    (ID_SEG_4X, SegmentOp::Speed4x),
    (ID_SEG_8X, SegmentOp::Speed8x),
    (ID_SEG_CUT, SegmentOp::Cut),
];

pub(super) fn sync_plan_trim(s: &State, span: Option<[u32; 2]>) {
    let Some([a, b]) = span else { return };
    let mut plan = s.plan.borrow_mut();
    if plan.trim == [a, b] {
        return;
    }
    // Trimming compacts the segment array. Never redirect the trash action
    // to a neighbor that happened to inherit the selected clip's index.
    let keep = s
        .selected_seg
        .get()
        .and_then(|i| plan.segments().get(i))
        .and_then(|seg| {
            let start = seg.start_ms.max(a);
            (seg.end_ms.min(b).saturating_sub(start) >= MIN_SEG_MS).then_some(start)
        });
    plan.set_trim(a, b);
    s.selected_seg
        .set(keep.and_then(|start| plan.hit_segment(start)));
}

pub(super) unsafe fn handle_segment_command(h: HWND, s: &State, id: u16) -> bool {
    if matches!(id, ID_SEG_AUTO_IDLE | ID_SEG_CLEAR_SPEED) {
        let mut plan = s.plan.borrow_mut();
        let keep = s
            .selected_seg
            .get()
            .and_then(|i| plan.segments().get(i))
            .copied();
        let mut target = keep.map(|seg| seg.start_ms);
        if id == ID_SEG_AUTO_IDLE {
            let Some([a, b]) = range(h, s) else {
                return true;
            };
            plan.set_trim(a, b);
            target = plan.add_idle_speeds(&s.preview.idle_spans).or(target);
        } else {
            plan.clear_speeds();
        }
        s.selected_seg
            .set(target.and_then(|ms| plan.hit_segment(ms)));
        return true;
    }
    let op = SEG_OPS
        .iter()
        .find(|&&(bid, _)| bid == id)
        .map(|&(_, op)| op);
    if op.is_none() && id != ID_SEG_DELETE_SPEED {
        return false;
    }
    if let Some(idx) = s.selected_seg.get() {
        let mut plan = s.plan.borrow_mut();
        if idx >= plan.len() {
            return true;
        }
        if let Some(op) = op {
            plan.set_op(idx, op);
        } else {
            plan.remove(idx);
            s.selected_seg
                .set(plan.len().checked_sub(1).map(|last| idx.min(last)));
        }
    }
    true
}

pub(super) unsafe fn update_segment_controls(h: HWND, s: &State) {
    let len = s.plan.borrow().len();
    if let Ok(btn) = GetDlgItem(Some(h), i32::from(ID_SEG_CLEAR_SPEED)) {
        let has_speed = s
            .plan
            .borrow()
            .segments()
            .iter()
            .any(|seg| seg.op != SegmentOp::Cut);
        let _ = EnableWindow(btn, has_speed);
    }
    if let Ok(btn) = GetDlgItem(Some(h), i32::from(ID_SEG_AUTO_IDLE)) {
        let mut candidate = *s.plan.borrow();
        let _ = EnableWindow(
            btn,
            range(h, s).is_some() && candidate.add_idle_speeds(&s.preview.idle_spans).is_some(),
        );
    }
    let selected = s.selected_seg.get().filter(|&i| i < len);
    s.selected_seg.set(selected);
    for id in [
        ID_SEG_2X,
        ID_SEG_4X,
        ID_SEG_8X,
        ID_SEG_CUT,
        ID_SEG_DELETE_SPEED,
    ] {
        if let Ok(btn) = GetDlgItem(Some(h), i32::from(id)) {
            let _ = EnableWindow(btn, selected.is_some());
            let _ = InvalidateRect(Some(btn), None, false);
        }
    }
}

pub(super) fn summary_info_text(s: &State, span: Option<[u32; 2]>, valid_stem: bool) -> String {
    if !valid_stem {
        return ui_text::text("record-export-name-invalid").to_owned();
    }
    let Some([a, b]) = span else {
        return ui_text::text("record-trim-invalid").to_owned();
    };
    let plan = s.plan.borrow();
    let estimate = |ms| timing::estimate(s.preview.bytes, s.preview.duration, ms, s.scale.get());
    if plan.is_empty() {
        return ui_text::format3(
            "record-trim-info",
            "selected",
            format_timecode(b - a),
            "total",
            format_timecode(s.preview.duration),
            "estimate",
            estimate(b - a),
        );
    }
    if !plan.is_valid_export() {
        return ui_text::text("record-trim-all-cut-invalid").to_owned();
    }
    let output = plan.output_duration_ms();
    ui_text::format(
        "record-trim-plan-summary",
        &[
            ("raw", format_timecode(plan.raw_duration_ms()).into()),
            ("out", format_timecode(output).into()),
            ("saved", plan.saved_percent().to_string().into()),
            ("estimate", estimate(output).into()),
        ],
    )
}

pub(super) fn style_for_segment_button(s: &State, id: u16) -> Option<(Style, u32)> {
    if id == ID_SEG_AUTO_IDLE {
        return Some((Style::Pill { active: false }, modal_shell::BG_CARD));
    }
    if let Some(&(_, op)) = SEG_OPS.iter().find(|&&(bid, _)| bid == id) {
        let active = s
            .selected_seg
            .get()
            .and_then(|i| s.plan.borrow().segments().get(i).map(|seg| seg.op == op))
            .unwrap_or(false);
        return Some((Style::Segment { active }, modal_shell::BG_CARD));
    }
    matches!(id, ID_SEG_DELETE_SPEED | ID_SEG_CLEAR_SPEED)
        .then_some((Style::Ghost, modal_shell::BG_CARD))
}

fn segment_edge_ms(
    original_ms: u32,
    press_x: i32,
    x: i32,
    span_px: i64,
    duration: u32,
    deadzone_px: i32,
) -> u32 {
    let delta_px = i64::from(x) - i64::from(press_x);
    if delta_px.abs() < i64::from(deadzone_px) {
        return original_ms;
    }
    // Absolute hit coordinates are rounded for drawing. Apply relative
    // movement to the exact stored value instead of re-quantizing it.
    let delta_ms = (delta_px as f64 * f64::from(duration) / span_px as f64).round() as i64;
    (i64::from(original_ms) + delta_ms).clamp(0, i64::from(duration)) as u32
}

pub(super) unsafe fn dragged_edge_ms(
    bar: HWND,
    duration: u32,
    press_x: i32,
    x: i32,
    original: u32,
) -> u32 {
    segment_edge_ms(
        original,
        press_x,
        x,
        seek::Axis::new(bar, duration).width,
        duration,
        modal_shell::px(bar, 4),
    )
}

pub(super) unsafe fn begin_timeline_drag(
    bar: HWND,
    dialog: HWND,
    s: &State,
    x: i32,
) -> TimelineDrag {
    let axis = seek::Axis::new(bar, s.preview.duration);
    let px_at = |ms| axis.px(ms);
    let [a, b] = range(dialog, s).unwrap_or([0, s.preview.duration]);
    let (xa, xb) = (px_at(a), px_at(b));
    let trim_hot = modal_shell::px(bar, 7);
    if (x - xa).abs() <= trim_hot && (x - xa).abs() <= (x - xb).abs() {
        return TimelineDrag::Trim(false, x, a);
    }
    if (x - xb).abs() <= trim_hot {
        return TimelineDrag::Trim(true, x, b);
    }
    let ear_hot = modal_shell::px(bar, 5);
    let ms = axis.ms(x);
    let plan = s.plan.borrow();
    for (index, seg) in plan.segments().iter().enumerate() {
        let (xs, xe) = (px_at(seg.start_ms), px_at(seg.end_ms));
        let (ds, de) = (x.abs_diff(xs), x.abs_diff(xe));
        if ds.min(de) <= ear_hot as u32 {
            s.selected_seg.set(Some(index));
            let is_end = de < ds;
            let original_ms = if is_end { seg.end_ms } else { seg.start_ms };
            return TimelineDrag::SegEdge {
                index,
                is_end,
                press_x: x,
                original_ms,
                preview_ms: original_ms,
            };
        }
    }
    if let Some(index) = plan.hit_segment(ms) {
        s.selected_seg.set(Some(index));
        return TimelineDrag::SegClick(index, x);
    }
    let clamped = ms.clamp(a, b);
    TimelineDrag::NewSeg(x, clamped, clamped, false)
}

pub(super) unsafe fn update_timeline_drag(
    bar: HWND,
    dialog: HWND,
    s: &State,
    x: i32,
    drag: TimelineDrag,
) -> TimelineDrag {
    match drag {
        TimelineDrag::Trim(end, press, original) => {
            let ms = dragged_edge_ms(bar, s.preview.duration, press, x, original);
            set_scrub_ms(dialog, s, ms, end);
            drag
        }
        TimelineDrag::SegEdge {
            index,
            is_end,
            press_x,
            original_ms,
            preview_ms,
        } => {
            // Only commit at release; sweeping over another segment and back
            // must not delete it, and losing capture must leave the plan intact.
            let next_ms = dragged_edge_ms(bar, s.preview.duration, press_x, x, original_ms);
            if next_ms != preview_ms {
                let _ = InvalidateRect(Some(bar), None, false);
            }
            TimelineDrag::SegEdge {
                index,
                is_end,
                press_x,
                original_ms,
                preview_ms: next_ms,
            }
        }
        TimelineDrag::NewSeg(ax, ams, _, moved) => {
            let moved = moved || (x - ax).abs() >= modal_shell::px(bar, 4);
            let [a, b] = range(dialog, s).unwrap_or([0, s.preview.duration]);
            let cur = seek::Axis::new(bar, s.preview.duration).ms(x).clamp(a, b);
            let _ = InvalidateRect(Some(bar), None, false);
            TimelineDrag::NewSeg(ax, ams, cur, moved)
        }
        TimelineDrag::SegClick(_, anchor) => {
            if x.abs_diff(anchor) >= modal_shell::px(bar, 4) as u32 {
                seek::move_to(bar, dialog, s, x);
            }
            drag
        }
    }
}

fn locate_segment(s: &State, index: usize) {
    if let Some(seg) = s.plan.borrow().segments().get(index) {
        s.focus.set(ScrubFocus::Playhead(u32::midpoint(
            seg.start_ms,
            seg.end_ms,
        )));
    }
}

pub(super) unsafe fn finish_timeline_drag(
    bar: HWND,
    dialog: HWND,
    s: &State,
    x: i32,
    drag: TimelineDrag,
) {
    match drag {
        TimelineDrag::Trim(..) => {
            update_timeline_drag(bar, dialog, s, x, drag);
            return;
        }
        TimelineDrag::SegEdge {
            index,
            is_end,
            press_x,
            original_ms,
            ..
        } => {
            let ms = dragged_edge_ms(bar, s.preview.duration, press_x, x, original_ms);
            if ms != original_ms {
                let mut plan = s.plan.borrow_mut();
                if let Some(seg) = plan.segments().get(index).copied() {
                    let [a, b] = if is_end {
                        [seg.start_ms, ms]
                    } else {
                        [ms, seg.end_ms]
                    };
                    if let Some(i) = plan.resize_segment(index, a, b) {
                        s.selected_seg.set(Some(i));
                    }
                }
            } else {
                locate_segment(s, index);
            }
        }
        TimelineDrag::SegClick(index, anchor) => {
            if x.abs_diff(anchor) < modal_shell::px(bar, 4) as u32 {
                locate_segment(s, index);
            } else {
                seek::move_to(bar, dialog, s, x);
            }
        }
        TimelineDrag::NewSeg(ax, ams, ..) => {
            let [a, b] = range(dialog, s).unwrap_or([0, s.preview.duration]);
            let end_ms = seek::Axis::new(bar, s.preview.duration).ms(x).clamp(a, b);
            let (lo, hi) = (ams.min(end_ms), ams.max(end_ms));
            if (x - ax).abs() >= modal_shell::px(bar, 4) && hi - lo >= MIN_SEG_MS {
                let idx = s
                    .plan
                    .borrow_mut()
                    .upsert_segment(lo, hi, SegmentOp::Speed4x);
                s.selected_seg.set(idx.or(s.selected_seg.get()));
            } else {
                s.selected_seg.set(None);
                s.focus
                    .set(ScrubFocus::Playhead(end_ms.min(b.saturating_sub(1).max(a))));
            }
        }
    }
    update(dialog, s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_edge_uses_exact_time_and_relative_pointer_motion() {
        let edge_at = |x| segment_edge_ms(10_123, 53, x, 500, 100_000, 4);
        let mut plan = TimelinePlan::new(0, 100_000);
        let index = plan.upsert_segment(10_123, 20_456, SegmentOp::Cut).unwrap();
        for x in [53, 55, 50] {
            assert_eq!(edge_at(x), plan.segments()[index].start_ms);
        }
        assert_eq!(edge_at(58), 11_123);
        assert_eq!(edge_at(48), 9_123);
        assert_eq!(
            edge_at(53),
            10_123,
            "returning to the press point restores the exact boundary"
        );
        assert_eq!(edge_at(-600), 0);
        assert_eq!(edge_at(600), 100_000);
    }
}
