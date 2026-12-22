use super::*;

#[test]
fn segment_op_cycle_factors_badges_and_plan_copy_semantics() {
    let ops = [
        (SegmentOp::Speed4x, Some(4), "4×"),
        (SegmentOp::Speed8x, Some(8), "8×"),
        (SegmentOp::Cut, None, "✂"),
        (SegmentOp::Speed2x, Some(2), "2×"),
    ];
    let mut cur = SegmentOp::Speed4x;
    for &(expected, factor, badge) in &ops {
        assert_eq!(cur, expected);
        assert_eq!(cur.factor(), factor);
        assert_eq!(cur.badge(), badge);
        cur = cur.cycle();
    }
    assert_eq!(cur, SegmentOp::Speed4x);

    let mut plan = TimelinePlan::full(6_000);
    assert!(plan.is_empty());
    assert_eq!(plan.raw_duration_ms(), 6_000);
    assert_eq!(plan.saved_percent(), 0);
    assert_eq!(
        plan.upsert_segment(1_000, 2_000, SegmentOp::Speed2x),
        Some(0)
    );
    let copy: TimelinePlan = plan;
    assert_eq!(copy, plan);
    assert!(plan.set_op(0, SegmentOp::Speed8x));
    assert!(!plan.set_op(1, SegmentOp::Cut));
    assert_eq!(plan.hit_segment(999), None);
    assert_eq!(plan.hit_segment(1_000), Some(0));
    assert_eq!(plan.hit_segment(1_999), Some(0));
    assert_eq!(plan.hit_segment(2_000), None);
    assert!(plan.remove(0));
    assert!(!plan.remove(0));
    assert!(plan.is_empty());
}

#[test]
fn upsert_resolves_overlaps_splits_and_enforces_max_segments_and_min_length() {
    let mut plan = TimelinePlan::full(10_000);
    assert!(plan.upsert_segment(100, 299, SegmentOp::Speed4x).is_none());
    assert_eq!(plan.upsert_segment(1000, 4000, SegmentOp::Speed4x), Some(0));
    assert_eq!(plan.segments()[0].duration_ms(), 3000);

    // Splitting an existing segment in the middle preserves both outer flanks >= MIN_SEG_MS.
    assert_eq!(plan.upsert_segment(2000, 3000, SegmentOp::Cut), Some(1));
    assert_eq!(
        plan.segments(),
        &[
            TimelineSegment {
                start_ms: 1000,
                end_ms: 2000,
                op: SegmentOp::Speed4x,
            },
            TimelineSegment {
                start_ms: 2000,
                end_ms: 3000,
                op: SegmentOp::Cut,
            },
            TimelineSegment {
                start_ms: 3000,
                end_ms: 4000,
                op: SegmentOp::Speed4x,
            },
        ]
    );

    // Tiny sliver < MIN_SEG_MS on overlap edge is absorbed cleanly.
    assert_eq!(plan.upsert_segment(1150, 3850, SegmentOp::Speed8x), Some(0));
    assert_eq!(
        plan.segments(),
        &[TimelineSegment {
            start_ms: 1150,
            end_ms: 3850,
            op: SegmentOp::Speed8x,
        }]
    );

    // Fill to MAX_SEGMENTS (8); 9th distinct segment must fail without mutating plan.
    let mut capped = TimelinePlan::full(20_000);
    for i in 0..MAX_SEGMENTS as u32 {
        assert!(capped
            .upsert_segment(i * 1000, i * 1000 + 400, SegmentOp::Speed2x)
            .is_some());
    }
    let snapshot = capped;
    assert!(capped
        .upsert_segment(10_000, 10_400, SegmentOp::Cut)
        .is_none());
    assert_eq!(capped, snapshot);
}

#[test]
fn resize_set_trim_and_all_cut_validation_maintain_invariants() {
    let mut plan = TimelinePlan::new(500, 5000);
    assert_eq!(plan.upsert_segment(1000, 2000, SegmentOp::Speed2x), Some(0));
    assert_eq!(plan.upsert_segment(3000, 4000, SegmentOp::Speed4x), Some(1));
    assert_eq!(plan.resize_segment(0, 1200, 3500), Some(0));
    assert_eq!(plan.segments()[0].end_ms, 3500);
    assert_eq!(plan.segments()[1].start_ms, 3500);

    // Rejected resize (< MIN_SEG_MS or invalid index) leaves existing plan intact.
    let before = plan;
    assert!(plan.resize_segment(0, 1200, 1300).is_none());
    assert!(plan.resize_segment(9, 1200, 2000).is_none());
    assert_eq!(plan, before);

    // Trimming clips or drops segments shorter than MIN_SEG_MS.
    plan.set_trim(1000, 3600);
    assert_eq!(plan.len(), 1);
    assert_eq!(plan.segments()[0].end_ms, 3500);

    let mut cut_all = TimelinePlan::full(3000);
    assert!(cut_all.upsert_segment(0, 3000, SegmentOp::Cut).is_some());
    assert!(!cut_all.is_valid_export());
    assert_eq!(cut_all.output_duration_ms(), 0);
    assert_eq!(cut_all.saved_percent(), 100);

    let mut two_cuts = TimelinePlan::new(500, 2500);
    assert!(two_cuts.upsert_segment(500, 1500, SegmentOp::Cut).is_some());
    assert!(two_cuts
        .upsert_segment(1500, 2500, SegmentOp::Cut)
        .is_some());
    assert!(!two_cuts.is_valid_export());
}

#[test]
fn auto_detect_idle_extracts_long_spans_with_150ms_buffers_and_cap() {
    let spans = [
        [0, 1999],      // ignored (< 2000 ms)
        [2000, 4500],   // kept: [2150, 4350]
        [5000, 8000],   // clipped to trim[1] = 7500 -> [5150, 7350]
        [8000, 11_000], // outside trim -> ignored
    ];
    let plan = TimelinePlan::auto_detect_idle(&spans, [100, 7500]);
    assert_eq!(
        plan.segments(),
        &[
            TimelineSegment {
                start_ms: 2150,
                end_ms: 4350,
                op: SegmentOp::Speed4x,
            },
            TimelineSegment {
                start_ms: 5150,
                end_ms: 7350,
                op: SegmentOp::Speed4x,
            },
        ]
    );

    let many: Vec<[u32; 2]> = (0..12u32).map(|i| [i * 3000, i * 3000 + 2500]).collect();
    let capped = TimelinePlan::auto_detect_idle(&many, [0, 40_000]);
    assert_eq!(capped.len(), MAX_SEGMENTS);

    let mut draft = TimelinePlan::new(100, 7500);
    draft.upsert_segment(2600, 3100, SegmentOp::Cut).unwrap();
    draft
        .upsert_segment(5500, 6000, SegmentOp::Speed8x)
        .unwrap();
    assert_eq!(draft.add_idle_speeds(&spans), Some(2150));
    assert_eq!(draft.len(), 6);
    assert_eq!(draft.segments()[1].op, SegmentOp::Cut);
    assert_eq!(draft.segments()[4].op, SegmentOp::Speed8x);
    let original = draft.segments().to_vec();
    assert_eq!(draft.add_idle_speeds(&spans), None);
    assert_eq!(draft.segments(), original);
    draft.clear_speeds();
    draft.clear_speeds();
    assert_eq!(draft.trim, [100, 7500]);
    assert_eq!(draft.segments(), &original[1..2]);
}

#[test]
fn advance_preview_cursor_steps_by_speed_and_skips_cuts_without_stalling() {
    let mut plan = TimelinePlan::full(4000);
    plan.upsert_segment(1000, 2000, SegmentOp::Speed4x).unwrap();
    plan.upsert_segment(2000, 3000, SegmentOp::Cut).unwrap();

    // 1x segment: 50ms tick advances 50ms.
    assert_eq!(plan.advance_preview_cursor(200, 50), 250);
    // Crossing 1000 boundary: 20ms at 1x + 30ms*4 at 4x = 140ms -> 1120.
    assert_eq!(plan.advance_preview_cursor(980, 50), 1120);
    // Inside 4x segment: 50ms tick advances 200ms.
    assert_eq!(plan.advance_preview_cursor(1200, 50), 1400);
    // Starting inside Cut jumps over Cut without stalling and advances 50ms at 1x.
    assert_eq!(plan.advance_preview_cursor(2400, 50), 3050);
    // Crossing 4x end and Cut [2000, 3000) in one tick: 25ms*4 + Cut skip + 25ms*1 -> 3025.
    assert_eq!(plan.advance_preview_cursor(1900, 50), 3025);
    // Wrapping past end lands on first visible frame.
    assert_eq!(plan.advance_preview_cursor(3980, 50), 0);

    // Leading Cut wraps back to first visible start after Cut.
    let mut head_cut = TimelinePlan::full(2000);
    head_cut.upsert_segment(0, 1000, SegmentOp::Cut).unwrap();
    assert_eq!(head_cut.advance_preview_cursor(1980, 50), 1000);

    let mut fast = TimelinePlan::full(4000);
    fast.upsert_segment(0, 1000, SegmentOp::Speed2x).unwrap();
    fast.upsert_segment(1000, 3000, SegmentOp::Speed8x).unwrap();
    assert_eq!(fast.advance_preview_cursor(100, 50), 200);
    assert_eq!(fast.advance_preview_cursor(1200, 50), 1600);
}
