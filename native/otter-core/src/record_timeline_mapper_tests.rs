use super::*;
use crate::record_timeline_edits::SegmentOp;

fn feed_fps(
    mapper: &mut OutputTimelineMapper<u32>,
    fps: u32,
    total_ms: u32,
) -> Vec<(u32, u32, u32)> {
    let mut out = Vec::new();
    let count = total_ms * fps / 1000;
    for i in 0..count {
        let a = (i * 1000 + fps / 2) / fps;
        let b = (((i + 1) * 1000 + fps / 2) / fps).min(total_ms);
        mapper
            .push(a, b, i, |id, from, to| -> Result<(), ()> {
                out.push((id, from, to));
                Ok(())
            })
            .unwrap();
    }
    mapper
        .finish(|id, from, to| -> Result<(), ()> {
            out.push((id, from, to));
            Ok(())
        })
        .unwrap();
    out
}

#[test]
fn rejects_invalid_plan_or_zero_quant_and_handles_boundary_spans() {
    let mut all_cut = TimelinePlan::full(1000);
    all_cut.upsert_segment(0, 1000, SegmentOp::Cut).unwrap();
    assert!(OutputTimelineMapper::<u32>::new(all_cut, 20, 10).is_none());
    assert!(OutputTimelineMapper::<u32>::new(TimelinePlan::full(1000), 16, 0).is_none());

    let mut plan = TimelinePlan::full(2_000);
    plan.upsert_segment(1000, 1500, SegmentOp::Cut).unwrap();
    let mapper = OutputTimelineMapper::<u32>::new(plan, 16, 1).unwrap();
    assert_eq!(mapper.target_duration_ms(), 1_500);
    assert_eq!(mapper.total_output_eighths(), 1_500 * 8);
    assert_eq!(mapper.project_span(500, 500), None);
    assert_eq!(mapper.project_span(1000, 1500), None);
    assert_eq!(mapper.project_span(900, 1200), Some([900 * 8, 1000 * 8]));
    assert_eq!(mapper.project_span(1400, 1700), Some([1000 * 8, 1200 * 8]));
}

#[test]
fn eight_x_60fps_gif_and_apng_never_emit_sub_threshold_frames_or_drift() {
    let mut plan = TimelinePlan::full(4_000);
    plan.upsert_segment(0, 4_000, SegmentOp::Speed8x).unwrap();

    // GIF: min_step_ms = 20 (>= 2 cs), quant_ms = 10 -> total exactly 500ms (50 cs).
    let mut gif = OutputTimelineMapper::new(plan, 20, 10).unwrap();
    assert_eq!(gif.target_duration_ms(), 500);
    let gif_frames = feed_fps(&mut gif, 60, 4_000);
    assert!(!gif_frames.is_empty());
    let mut cursor = 0;
    for &(_, from, to) in &gif_frames {
        assert_eq!(from, cursor);
        let dur = to - from;
        assert_eq!(dur % 10, 0, "GIF frame duration must align to centiseconds");
        assert!(dur >= 20, "GIF frame duration {dur}ms violates >= 2cs rule");
        cursor = to;
    }
    assert_eq!(cursor, 500);

    // APNG / WebP: min_step_ms = 16, quant_ms = 1 -> total exactly 500ms, zero drift.
    let mut apng = OutputTimelineMapper::new(plan, 16, 1).unwrap();
    assert_eq!(apng.target_duration_ms(), 500);
    let apng_frames = feed_fps(&mut apng, 60, 4_000);
    let mut cursor = 0;
    for &(_, from, to) in &apng_frames {
        assert_eq!(from, cursor);
        assert!(to - from >= 16, "APNG frame {}ms < 16ms", to - from);
        cursor = to;
    }
    assert_eq!(cursor, 500);
}

#[test]
fn odd_tail_merges_and_mixed_speed_segments_preserve_exact_totals() {
    // 4080ms at 8x -> 510ms output; final 10ms tail must merge so every GIF frame >= 20ms.
    let mut tail_plan = TimelinePlan::full(4_080);
    tail_plan
        .upsert_segment(0, 4_080, SegmentOp::Speed8x)
        .unwrap();
    let mut gif = OutputTimelineMapper::new(tail_plan, 20, 10).unwrap();
    assert_eq!(gif.target_duration_ms(), 510);
    let frames = feed_fps(&mut gif, 60, 4_080);
    let mut cursor = 0;
    for &(_, from, to) in &frames {
        assert_eq!(from, cursor);
        assert!(to - from >= 20, "tail merged: got {}ms", to - from);
        cursor = to;
    }
    assert_eq!(cursor, 510);

    // 2x + 4x at 30fps for APNG (min_step_ms = 16).
    let mut multi = TimelinePlan::full(3_000);
    multi.upsert_segment(0, 1_000, SegmentOp::Speed2x).unwrap();
    multi
        .upsert_segment(1_000, 3_000, SegmentOp::Speed4x)
        .unwrap();
    let mut apng = OutputTimelineMapper::new(multi, 16, 1).unwrap();
    assert_eq!(apng.target_duration_ms(), 1_000);
    let apng_frames = feed_fps(&mut apng, 30, 3_000);
    let mut cursor = 0;
    for &(_, from, to) in &apng_frames {
        assert_eq!(from, cursor);
        assert!(to - from >= 16);
        cursor = to;
    }
    assert_eq!(cursor, 1_000);

    // Mixed Cut + 4x + 1x for MP4 (min_step_ms = 0, quant_ms = 1).
    let mut mix = TimelinePlan::new(200, 3200);
    mix.upsert_segment(500, 1500, SegmentOp::Cut).unwrap();
    mix.upsert_segment(1500, 2700, SegmentOp::Speed4x).unwrap();
    let mut mp4 = OutputTimelineMapper::new(mix, 0, 1).unwrap();
    assert!(!mp4.projects(0, 200));
    assert!(!mp4.projects(600, 1400));
    assert!(mp4.projects(1500, 2000));
    assert_eq!(mp4.target_duration_ms(), 1100);
    let mp4_frames = feed_fps(&mut mp4, 60, 3400);
    let mut cursor = 0;
    for &(id, from, to) in &mp4_frames {
        assert_eq!(from, cursor, "contiguous frame {id}");
        assert!(from < to);
        cursor = to;
    }
    assert_eq!(cursor, 1100);
}

#[test]
fn mapper_propagates_emitter_errors_without_swallowing() {
    let plan = TimelinePlan::full(1_000);
    let mut m1 = OutputTimelineMapper::new(plan, 16, 1).unwrap();
    let err = m1.push(0, 50, 1u32, |_, _, _| Err("boom")).unwrap_err();
    assert_eq!(err, "boom");

    let mut m2 = OutputTimelineMapper::new(plan, 200, 1).unwrap();
    m2.push(0, 50, 1u32, |_, _, _| Ok::<_, &str>(())).unwrap();
    assert_eq!(
        m2.finish(|_, _, _| Err("finish_boom")).unwrap_err(),
        "finish_boom"
    );
}

#[test]
fn gif_quantizes_fractional_ms_directly_without_double_rounding() {
    let mut plan = TimelinePlan::full(239);
    plan.upsert_segment(0, 239, SegmentOp::Speed4x).unwrap();
    // 59.75 ms -> 60 ms, not an integer-ms estimate used as a new input.
    let mapper = OutputTimelineMapper::<()>::new(plan, 20, 10).unwrap();
    assert_eq!(mapper.total_output_eighths(), 478);
    assert_eq!(mapper.target_duration_ms(), 60);
    let mut just_below = TimelinePlan::full(219);
    just_below
        .upsert_segment(0, 219, SegmentOp::Speed4x)
        .unwrap();
    // 54.75 ms -> 50 ms; rounding to 55 first incorrectly emitted 60.
    let mapper = OutputTimelineMapper::<()>::new(just_below, 20, 10).unwrap();
    assert_eq!(mapper.target_duration_ms(), 50);
}
