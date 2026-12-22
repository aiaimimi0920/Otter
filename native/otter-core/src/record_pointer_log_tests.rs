//! Deterministic tests for privacy-strict pointer telemetry and timeline remapping.
use super::*;
use crate::record_timeline_edits::SegmentOp;

#[test]
fn enforces_throttle_and_hard_caps() {
    let mut log = PointerLog::new([1920, 1080]);
    assert!(log.push_sample(0, 10.0, 20.0));
    // Within 16ms and small delta -> throttled.
    assert!(!log.push_sample(8, 12.0, 22.0));
    // Within 16ms but large jump -> admitted.
    assert!(log.push_sample(8, 200.0, 20.0));
    // Out-of-order timestamp rejected.
    assert!(!log.push_sample(4, 300.0, 20.0));
    // Coordinates clamped strictly to viewport.
    assert!(log.push_sample(40, -50.0, 5000.0));
    assert_eq!(log.samples().last().unwrap().x, 0.0);
    assert_eq!(log.samples().last().unwrap().y, 1080.0);

    let mut full = PointerLog::new([100, 100]);
    for i in 0..(MAX_POINTER_SAMPLES as u32 + 50) {
        full.push_sample(i * 16, 10.0, 10.0);
    }
    assert_eq!(full.samples().len(), MAX_POINTER_SAMPLES);

    for i in 0..(MAX_CLICK_EVENTS as u32 + 50) {
        full.push_click(i * 10, 10.0, 10.0, RippleButton::Left, i % 2 == 0);
    }
    assert_eq!(full.clicks().len(), MAX_CLICK_EVENTS);
}

#[test]
fn trim_inside_a_sample_gap_preserves_motion_without_replaying_clicks() {
    let mut log = PointerLog::new([300, 150]);
    log.push_sample(0, 0., 40.);
    log.push_sample(200, 200., 40.);
    log.push_click(0, 0., 40., RippleButton::Left, true);
    let output = log.remap_for_timeline(&TimelinePlan::new(50, 100));
    assert_eq!(output.sample_raw(0), Some((50., 40.)));
    assert_eq!(output.sample_raw(49), Some((99., 40.)));
    assert!(output.clicks().is_empty());
}

#[test]
fn remaps_pointer_log_and_zoom_plan_across_cut_and_4x_speed() {
    let mut log = PointerLog::new([1000, 800]);
    for t in [0u32, 500, 1500, 2500, 3500] {
        log.push_sample(t, t as f32 / 4.0, 400.0);
        log.push_click(t, t as f32 / 4.0, 400.0, RippleButton::Left, true);
    }
    // Timeline [0, 4000]: Cut [1000, 2000], Speed4x [2000, 4000].
    // Output: [0..1000) <- [0..1000), [1000..1500) <- [2000..4000) at 4x.
    let mut plan = TimelinePlan::new(0, 4000);
    assert!(plan.upsert_segment(1000, 2000, SegmentOp::Cut).is_some());
    assert!(plan
        .upsert_segment(2000, 4000, SegmentOp::Speed4x)
        .is_some());

    let remapped = log.remap_for_timeline(&plan);
    let click_times: Vec<u32> = remapped.clicks().iter().map(|c| c.t_ms).collect();
    assert_eq!(click_times, vec![0, 500, 1125, 1375]);

    // Zoom spanning [500, 3200] splits around the cut [1000, 2000], then coalesces cleanly
    // in output time [500, 1000] + [1000, 1300] => [500, 1300] with identical focus.
    let zoom = ZoomPlan::from_segments(&[ZoomSegment {
        start_ms: 500,
        end_ms: 3200,
        scale: 1.8,
        focus_x: 0.5,
        focus_y: 0.5,
    }]);
    let rz = remap_zoom_plan(&zoom, &plan);
    assert_eq!(rz.len(), 1);
    assert_eq!(
        (rz.segments()[0].start_ms, rz.segments()[0].end_ms),
        (500, 1300)
    );

    // A zoom straddling a cut with a non-cut tail across different focus points stays split.
    let zoom2 = ZoomPlan::from_segments(&[
        ZoomSegment {
            start_ms: 500,
            end_ms: 1500,
            scale: 1.8,
            focus_x: 0.2,
            focus_y: 0.2,
        },
        ZoomSegment {
            start_ms: 1500,
            end_ms: 3200,
            scale: 2.2,
            focus_x: 0.8,
            focus_y: 0.8,
        },
    ]);
    let rz2 = remap_zoom_plan(&zoom2, &plan);
    assert_eq!(rz2.len(), 2);
    assert_eq!(
        (rz2.segments()[0].start_ms, rz2.segments()[0].end_ms),
        (500, 1000)
    );
    assert_eq!(
        (rz2.segments()[1].start_ms, rz2.segments()[1].end_ms),
        (1000, 1300)
    );
}
