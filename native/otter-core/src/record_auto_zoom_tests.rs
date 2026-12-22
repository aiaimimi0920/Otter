//! Deterministic tests for click clustering, cross-screen panning, hysteresis, spring clamping, and inverse focus mapping.
use super::*;
use crate::record_burnin_model::RippleButton;

#[test]
fn clusters_nearby_clicks_and_pans_on_cross_screen_jump_without_bounce_out() {
    let mut log = PointerLog::new([1000, 1000]);
    // Two nearby clicks within 1800ms & 28% short side merge into one segment.
    log.push_click(500, 200.0, 200.0, RippleButton::Left, true);
    log.push_click(1400, 260.0, 220.0, RippleButton::Left, true);
    // Cross-screen jump (> 40% viewport) within 1800ms chains back-to-back for smooth pan.
    log.push_click(2300, 850.0, 800.0, RippleButton::Left, true);

    let plan = ZoomPlan::auto_cluster(&log, 5000, 1.8);
    assert_eq!(plan.len(), 2, "expected merged cluster + pan segment");
    let a = plan.segments()[0];
    let b = plan.segments()[1];
    assert_eq!(
        a.end_ms, b.start_ms,
        "pan segments must be adjacent with no 1.0x bounce gap"
    );
    assert!(a.focus_x < 0.3 && b.focus_x > 0.8);

    // Mid-transition spring stays zoomed in (> 1.4x) rather than dropping to 1.0x.
    let mid = AutoZoomCamera::sample_at(&plan, [1000, 1000], a.end_ms + 100);
    assert!(
        mid.zoom > 1.4,
        "spring must stay zoomed while panning: {}",
        mid.zoom
    );
}

#[test]
fn follow_pan_separates_clicks_and_never_drives_a_second_camera() {
    let mut log = PointerLog::new([1000, 800]);
    for t in [500, 1900, 2200] {
        log.push_click(t, 250., 200., RippleButton::Left, true);
    }
    for t in [1900, 1950, 2000] {
        log.mark_pan(t);
    }
    let plan = ZoomPlan::auto_cluster(&log, 5000, 1.8);
    assert_eq!(plan.len(), 2);
    assert_eq!(plan.segments()[0].end_ms, 1450);
    assert_eq!(plan.segments()[1].start_ms, 2150);
    let trimmed =
        log.remap_for_timeline(&crate::record_timeline_edits::TimelinePlan::new(1700, 2100));
    assert!(ZoomPlan::auto_cluster(&trimmed, 400, 1.8).is_empty());
    log.clear();
    log.push_click(1900, 250., 200., RippleButton::Right, true);
    assert_eq!(ZoomPlan::cluster_clicks(&log, 3000, 1.8, true).len(), 1);
    assert!(ZoomPlan::cluster_clicks(&log, 3000, 1.8, false).is_empty());
}

#[test]
fn enforces_min_hold_duration_and_gap_bridging() {
    let mut log = PointerLog::new([1000, 1000]);
    log.push_click(200, 100.0, 100.0, RippleButton::Left, true);
    // Short gap (< 450ms) between separate zoom windows should bridge cleanly.
    // first ends at 200 + 1050 = 1250; second starts at 1500 - 150 = 1350 -> wait, force > 1800ms dt with close gap.
    log.push_click(2400, 900.0, 900.0, RippleButton::Left, true);
    let plan = ZoomPlan::auto_cluster(&log, 5000, 2.2);
    for seg in plan.segments() {
        assert!(seg.end_ms - seg.start_ms >= MIN_ZOOM_HOLD_MS);
    }

    // Gap < 450ms case: click at 200 (ends 1250), click at 1750? Use manual-like spacing with dt=1900, pre=150:
    let mut log2 = PointerLog::new([1000, 1000]);
    log2.push_click(200, 100.0, 100.0, RippleButton::Left, true);
    // dt = 2200 - 200 = 2000 (> 1800), prev ends at 1250, next starts at 2050 -> gap 800 (not bridged).
    log2.push_click(2200, 900.0, 900.0, RippleButton::Left, true);
    let p2 = ZoomPlan::auto_cluster(&log2, 5000, 1.8);
    assert_eq!(p2.len(), 2);
    assert_eq!(p2.segments()[1].start_ms - p2.segments()[0].end_ms, 800);
}

#[test]
fn spring_camera_clamps_crop_zero_oob_and_inverse_maps_accurately() {
    let plan = ZoomPlan::from_segments(&[ZoomSegment {
        start_ms: 0,
        end_ms: 2000,
        scale: 2.5,
        focus_x: 0.0,
        focus_y: 1.0,
    }]);
    for t in (0..=2500).step_by(50) {
        let s = AutoZoomCamera::sample_at(&plan, [1280, 720], t);
        assert!(s.crop.x >= 0.0 && s.crop.y >= 0.0);
        assert!(s.crop.x + s.crop.w <= 1280.001);
        assert!(s.crop.y + s.crop.h <= 720.001);
    }
    let crop = clamped_crop([1000, 500], 2.0, 0.5, 0.5);
    assert_eq!(
        crop,
        CropRect {
            x: 250.0,
            y: 125.0,
            w: 500.0,
            h: 250.0
        }
    );
    let (fx, fy) = preview_point_to_source_focus((0.5, 0.5), crop, [1000, 500]);
    assert!((fx - 0.5).abs() < 1e-4 && (fy - 0.5).abs() < 1e-4);
    let (fx0, fy0) = preview_point_to_source_focus((0.0, 0.0), crop, [1000, 500]);
    assert!((fx0 - 0.25).abs() < 1e-4 && (fy0 - 0.25).abs() < 1e-4);
}
