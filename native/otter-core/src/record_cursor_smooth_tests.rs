//! Deterministic tests for smooth cursor clamping, click bounce, and antialiased opaque compositing.
use super::*;
use crate::record_auto_zoom::clamped_crop;
use crate::record_burnin_model::RippleButton;

#[test]
fn cursor_clamps_inside_bounds_and_bounces_on_click() {
    let mut log = PointerLog::new([200, 200]);
    log.push_sample(0, 10.0, 10.0);
    log.push_sample(100, 190.0, 190.0);
    log.push_click(100, 190.0, 190.0, RippleButton::Left, true);

    assert!((click_bounce_scale(&log, 100) - 1.0).abs() < 0.01);
    assert!(click_bounce_scale(&log, 140) < 0.90);
    assert!((click_bounce_scale(&log, 300) - 1.0).abs() < 1e-4);

    let mut solver = SmoothCursorSolver::new();
    let crop = clamped_crop([200, 200], 1.0, 0.5, 0.5);
    let f = solver.sample(&log, 500, crop, [200, 200]);
    assert!(f.visible);
    assert!(f.x >= 0.0 && f.x <= 199.0 && f.y >= 0.0 && f.y <= 199.0);
    assert!(f.x > 100.0 && f.y > 100.0);
}

#[test]
fn composite_smooth_cursor_draws_opaque_white_body_and_handles_edges() {
    let (w, h) = (64u32, 64u32);
    let mut buf = [20u8, 40, 80, 255].repeat((w * h) as usize);
    let cur = CursorFrame {
        x: 20.0,
        y: 20.0,
        scale: 1.0,
        visible: true,
    };
    composite_smooth_cursor(&mut buf, w, h, 1.0, cur);
    assert!(buf.chunks_exact(4).all(|px| px[3] == 255));
    // Inside arrow body should be bright white.
    let inside = ((28 * w + 23) * 4) as usize;
    assert!(buf[inside] > 230 && buf[inside + 1] > 230 && buf[inside + 2] > 230);
    // Corner edge clamping must not panic.
    composite_smooth_cursor(
        &mut buf,
        w,
        h,
        1.5,
        CursorFrame {
            x: 63.0,
            y: 63.0,
            scale: 1.0,
            visible: true,
        },
    );
}
