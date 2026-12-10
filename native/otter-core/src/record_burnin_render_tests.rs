use super::*;
use crate::anim_quantize::opaque_bgra;
use crate::record_burnin_model::{BurninState, Modifiers, RippleButton};

#[test]
fn burnin_ripples_and_keycaps_preserve_opaque_alpha_and_dodge_bottom_left_cursor() {
    let (w, h) = (360u32, 200u32);
    let mut state = BurninState::default();
    state.push_click(180.0, 90.0, RippleButton::Left, 100);
    state.release_button(RippleButton::Left, 130);
    state.push_key(
        b'S' as u16,
        Modifiers {
            ctrl: true,
            ..Default::default()
        },
        150,
    );
    state.push_key(
        b'S' as u16,
        Modifiers {
            ctrl: true,
            ..Default::default()
        },
        300,
    );
    let snap = state.snapshot(320, 1.0, true, true);
    let mut frame = [28u8, 36, 48, 255].repeat((w * h) as usize);
    composite(&mut frame, w, h, 1.0, &snap);
    assert!(opaque_bgra(&frame));

    // Bottom-left quadrant receives keycap pill when cursor is away.
    let bl_changed = (h - 45..h)
        .flat_map(|y| (0..120).map(move |x| (y * w + x) as usize * 4))
        .any(|off| frame[off..off + 3] != [28, 36, 48]);
    assert!(bl_changed);

    // Cursor inside bottom-left proximity causes automatic dodge to bottom-right.
    let mut dodged = [28u8, 36, 48, 255].repeat((w * h) as usize);
    let mut state2 = BurninState::default();
    state2.push_key(
        0x74, // F5
        Modifiers::default(),
        100,
    );
    state2.update_cursor(24.0, (h - 20) as f32);
    let snap2 = state2.snapshot(120, 1.0, true, true);
    composite(&mut dodged, w, h, 1.0, &snap2);
    assert!(opaque_bgra(&dodged));
    let bl_clean = (h - 45..h)
        .flat_map(|y| (0..120).map(move |x| (y * w + x) as usize * 4))
        .all(|off| dodged[off..off + 3] == [28, 36, 48]);
    let br_changed = (h - 45..h)
        .flat_map(|y| (w - 120..w).map(move |x| (y * w + x) as usize * 4))
        .any(|off| dodged[off..off + 3] != [28, 36, 48]);
    assert!(bl_clean && br_changed);
}

#[test]
fn out_of_bounds_ripples_and_empty_snapshots_never_panic_or_corrupt_alpha() {
    let mut frame = [10u8, 20, 30, 255].repeat(64 * 64);
    let mut state = BurninState::default();
    state.push_click(-25.0, -25.0, RippleButton::Middle, 0);
    let snap = state.snapshot(120, 2.0, true, true);
    composite(&mut frame, 64, 64, 2.0, &snap);
    assert!(opaque_bgra(&frame));

    let untouched = [10u8, 20, 30, 255].repeat(64 * 64);
    composite(&mut frame, 0, 64, 1.0, &BurninSnapshot::default());
    assert_eq!(frame.len(), untouched.len());
}

#[test]
fn extreme_dimensions_are_rejected_without_overflow_or_writes() {
    let mut frame = [15, 20, 25, 255];
    let expected = frame;
    let empty = BurninSnapshot::default();
    for (w, h) in [(0, 1), (1, 0), (u32::MAX, u32::MAX), (32, 32)] {
        composite(&mut frame, w, h, 1.0, &empty);
        assert_eq!(frame, expected, "invalid extent: {w}x{h}");
    }
}

#[test]
fn extreme_dpi_and_narrow_frames_clip_keycaps_without_touching_alpha() {
    let mut state = BurninState::default();
    assert!(state.push_key(
        b'P' as u16,
        Modifiers {
            ctrl: true,
            alt: true,
            shift: true,
            win: true
        },
        0
    ));
    for (w, h, dpi) in [(1, 1, 4.0), (8, 24, 0.5), (53, 12, 3.0), (333, 76, 2.0)] {
        let mut frame = [4, 17, 26, 255].repeat((w * h) as usize);
        let snap = state.snapshot(20, dpi, true, true);
        composite(&mut frame, w, h, dpi, &snap);
        assert!(opaque_bgra(&frame), "clip at {w}x{h} / {dpi}");
    }
}

#[test]
fn keycap_render_leaves_pixels_unchanged_after_exact_expiry() {
    let mut state = BurninState::default();
    state.push_key(0x74, Modifiers::default(), 100);
    let base = [5, 15, 25, 255].repeat(260 * 100);
    let mut out = base.clone();
    let expiry = 100 + crate::record_burnin_model::SHORTCUT_TOTAL_MS;
    composite(
        &mut out,
        260,
        100,
        1.0,
        &state.snapshot(200, 1.0, true, true),
    );
    assert_ne!(out, base);
    out.copy_from_slice(&base);
    composite(
        &mut out,
        260,
        100,
        1.0,
        &state.snapshot(expiry, 1.0, true, true),
    );
    assert_eq!(out, base);
}
