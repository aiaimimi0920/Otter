use super::*;
use crate::{
    anim_quantize::opaque_bgra,
    record_burnin_model::{BurninState, Modifiers, RippleButton},
    record_burnin_render::{composite_with_pip, keycap_bounds},
};

fn asymmetric_webcam(side: u32) -> Vec<u8> {
    let mut out = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let off = ((y * side + x) * 4) as usize;
            let left = x < side / 2;
            let px = if left {
                [20, 40, 220, 255]
            } else {
                [220, 180, 20, 255]
            };
            out[off..off + 4].copy_from_slice(&px);
        }
    }
    out
}

#[test]
fn edited_pip_projects_export_geometry_and_shrinks_without_corner_jumps() {
    let size = [3840, 2160];
    let style = PipStyle::default();
    let at = |u, canvas, zoom| {
        PipEdit {
            anchor: Some((u, 0.25)),
            size_percent: 150,
        }
        .placement(size, canvas, style, (1., 1.), zoom)
    };
    let full = at(0.5, size, 1.0);
    assert_eq!(full.rect, [1680, 420, 480, 480]);
    assert_eq!(at(0.5, [480, 270], 1.0).rect, [210, 53, 60, 60]);
    assert_eq!(at(0.5, size, 1.05), full);
    assert_eq!(at(0.5, size, 1.5).rect, [1728, 444, 384, 384]);
    assert!(at(0.5001, size, 2.).rect[0].abs_diff(at(0.4999, size, 2.).rect[0]) <= 1);
    let transition = |u| {
        PipEdit::default()
            .placement(size, size, style, (u, 1.), 2.)
            .rect[0]
    };
    assert!(transition(0.5001).abs_diff(transition(0.4999)) <= 1);
    assert!(!full.contains([1680., 420.]));
    assert!(full.contains([1920., 660.]));
    assert_eq!(at(1., size, 1.).rect[0], 3360);
}

#[test]
fn record_webcam_pip_odd_diameter_preserves_nearest_neighbor_midpoint() {
    let (w, h) = (480, 307);
    for side in [64u32, 320] {
        let src: Vec<u8> = (0..side)
            .flat_map(|y| (0..side).flat_map(move |x| [x as u8, y as u8, 0, 255]))
            .collect();
        for mirror in [false, true] {
            let style = PipStyle {
                size: PipSize::Medium,
                mirror,
                ..PipStyle::default()
            };
            let [rx, ry, d, _] = pip_rect_on_canvas(w, h, 1.0, style, style.corner.target_uv());
            assert_eq!(d, 83);
            let mut frame = [0, 0, 0, 255].repeat((w * h) as usize);
            composite_webcam_pip(
                &mut frame,
                w,
                h,
                1.0,
                &src,
                side,
                style,
                style.corner.target_uv(),
                0,
            );
            let center = (((ry + d / 2) as u32 * w + (rx + d / 2) as u32) * 4) as usize;
            assert_eq!(
                &frame[center..center + 4],
                &[(side / 2) as u8, (side / 2) as u8, 0, 255],
                "side={side}, mirror={mirror}"
            );
        }
    }
}

#[test]
fn record_webcam_pip_circle_squircle_mirror_vu_and_opaque_alpha() {
    let (w, h, side) = (480u32, 320u32, 64u32);
    let src = asymmetric_webcam(side);
    for shape in [PipShape::Circle, PipShape::Squircle] {
        let mut mirrored = [30u8, 40, 50, 255].repeat((w * h) as usize);
        let mut unmirrored = mirrored.clone();
        let mut style = PipStyle {
            shape,
            size: PipSize::Medium,
            corner: PipCorner::BottomRight,
            mirror: true,
        };
        composite_webcam_pip(
            &mut mirrored,
            w,
            h,
            1.0,
            &src,
            side,
            style,
            style.corner.target_uv(),
            0,
        );
        style.mirror = false;
        composite_webcam_pip(
            &mut unmirrored,
            w,
            h,
            1.0,
            &src,
            side,
            style,
            style.corner.target_uv(),
            0,
        );
        assert!(opaque_bgra(&mirrored));
        assert!(opaque_bgra(&unmirrored));

        let [rx, ry, d, _] = pip_rect_on_canvas(w, h, 1.0, style, style.corner.target_uv());
        let cy = (ry + d / 2) as u32;
        let left_x = (rx + d / 4) as u32;
        let right_x = (rx + d * 3 / 4) as u32;
        let off_m = ((cy * w + left_x) * 4) as usize;
        let off_u = ((cy * w + left_x) * 4) as usize;
        // Mirrored left samples right half (B=220), unmirrored left samples left half (R=220).
        assert!(mirrored[off_m] > 180 && mirrored[off_m + 2] < 60);
        assert!(unmirrored[off_u + 2] > 180 && unmirrored[off_u] < 60);
        let off_mr = ((cy * w + right_x) * 4) as usize;
        assert!(mirrored[off_mr + 2] > 180);
    }

    // Ring transitions from muted slate (#586375) to Otter signal lime (#D9FF38) when mic VU > 180.
    let style = PipStyle::default();
    let [rx, ry, d, _] = pip_rect_on_canvas(w, h, 1.0, style, style.corner.target_uv());
    let mut quiet = [0u8, 0, 0, 255].repeat((w * h) as usize);
    let mut loud = quiet.clone();
    composite_webcam_pip(
        &mut quiet,
        w,
        h,
        1.0,
        &src,
        side,
        style,
        style.corner.target_uv(),
        50,
    );
    composite_webcam_pip(
        &mut loud,
        w,
        h,
        1.0,
        &src,
        side,
        style,
        style.corner.target_uv(),
        480,
    );
    let ring_x = (rx + d / 2) as u32;
    let ring_y = (ry + 1) as u32;
    let off = ((ring_y * w + ring_x) * 4) as usize;
    assert!(
        quiet[off] > quiet[off + 1] && quiet[off] > loud[off] && quiet[off + 1] < 120,
        "quiet slate ring should stay muted cool slate (B > G, subdued luminance)"
    );
    assert!(
        loud[off + 1] > 200 && loud[off + 2] > 190 && loud[off] < 80,
        "active VU ring should light up Otter #D9FF38 signal lime (G, R >> B)"
    );

    // 0.22 anchor smoothing converges monotonically across corners.
    let mut anchor = PipAnchor::new(PipCorner::BottomRight);
    for _ in 0..40 {
        anchor.step(PipCorner::TopLeft);
    }
    assert_eq!(anchor.uv(), (0.0, 0.0));
}

#[test]
fn record_webcam_pip_bottom_left_dodges_burnin_keycap_without_overlap() {
    let (w, h, side) = (480u32, 320u32, 64u32);
    let src = asymmetric_webcam(side);
    let style = PipStyle {
        corner: PipCorner::BottomLeft,
        ..PipStyle::default()
    };
    let mut state = BurninState::default();
    state.push_key(0x74, Modifiers::default(), 100);
    let snap = state.snapshot(120, 1.0, true, true);
    let cap = snap.keycap.as_ref().unwrap();
    let pip_rc = pip_rect_on_canvas(w, h, 1.0, style, style.corner.target_uv());
    let cap_rc = keycap_bounds(w, h, 1.0, cap, None, Some((style.corner, pip_rc))).unwrap();

    let overlap_x = cap_rc[0] < pip_rc[0] + pip_rc[2] && cap_rc[0] + cap_rc[2] > pip_rc[0];
    let overlap_y = cap_rc[1] < pip_rc[1] + pip_rc[3] && cap_rc[1] + cap_rc[3] > pip_rc[1];
    assert!(
        !(overlap_x && overlap_y),
        "keycap {cap_rc:?} overlapped pip {pip_rc:?}"
    );
    assert!(
        cap_rc[0] > (w as i32) / 2,
        "keycap must move to bottom-right"
    );

    let mut frame = [20u8, 25, 30, 255].repeat((w * h) as usize);
    composite_webcam_pip(
        &mut frame,
        w,
        h,
        1.0,
        &src,
        side,
        style,
        style.corner.target_uv(),
        0,
    );
    composite_with_pip(&mut frame, w, h, 1.0, &snap, Some((style.corner, pip_rc)));
    assert!(opaque_bgra(&frame));
    for (w, h) in [(80, 120), (180, 130), (480, 320)] {
        for uv in [(0.0, 1.0), (0.25, 1.0), (0.75, 1.0), (1.0, 0.6)] {
            let [px, py, pw, ph] = pip_rect_on_canvas(w, h, 1.0, style, uv);
            let obstacle = Some((style.corner, [px, py, pw, ph]));
            if let Some([x, y, cw, ch]) = keycap_bounds(w, h, 1.0, cap, None, obstacle) {
                assert!(x + cw <= px || px + pw <= x || y + ch <= py || py + ph <= y);
            }
        }
    }
}

#[test]
fn record_world_ripple_follow_tests() {
    let mut state = BurninState::default();
    state.push_click(300.0, 200.0, RippleButton::Left, 100);
    let snap_a = state.snapshot_at(150, [100.0, 50.0], 1.0, true, false);
    let snap_b = state.snapshot_at(150, [180.0, 50.0], 1.0, true, false);
    assert_eq!(snap_a.ripples.len(), 1);
    assert_eq!(snap_b.ripples.len(), 1);
    assert!((snap_a.ripples[0].x - 200.0).abs() < 1e-4);
    assert!((snap_a.ripples[0].y - 150.0).abs() < 1e-4);
    assert!((snap_b.ripples[0].x - 120.0).abs() < 1e-4);
    assert!((snap_b.ripples[0].y - 150.0).abs() < 1e-4);
}

#[test]
fn record_webcam_pip_preview_pbgra_placeholder_and_size_stepping() {
    assert_eq!(PipSize::Small.step(120), PipSize::Medium);
    assert_eq!(PipSize::Medium.step(120), PipSize::Large);
    assert_eq!(PipSize::Large.step(120), PipSize::Large);
    assert_eq!(PipSize::Large.step(-120), PipSize::Medium);
    assert_eq!(PipSize::Medium.step(-120), PipSize::Small);
    assert_eq!(PipSize::Small.step(-120), PipSize::Small);

    assert_eq!(pip_diameter(1920, 1080, 1.0, PipSize::Large), 320);
    assert_eq!(pip_diameter(200, 150, 1.0, PipSize::Small), 72);

    let side = 96u32;
    let mut pbgra = vec![99u8; (side * side * 4) as usize];
    render_preview_pbgra(&mut pbgra, side, 1.0, None, PipStyle::default(), 0);
    // Outer corners outside SDF + shadow must be fully transparent zeroed premultiplied.
    assert_eq!(&pbgra[0..4], &[0, 0, 0, 0]);
    let corner_tr = ((side - 1) * 4) as usize;
    assert_eq!(&pbgra[corner_tr..corner_tr + 4], &[0, 0, 0, 0]);
    // Center pixel uses opaque placeholder (#11161E -> BGR [0x1E, 0x16, 0x11, 255]).
    let center = ((side / 2 * side + side / 2) * 4) as usize;
    assert_eq!(&pbgra[center..center + 4], &[0x1E, 0x16, 0x11, 255]);
    // Soft shadow pixel just outside the SDF circle has 0 < alpha < 255 and zero RGB.
    let shadow = ((3 * side + side / 2) * 4) as usize;
    assert_eq!(&pbgra[shadow..shadow + 3], &[0, 0, 0]);
    assert!(pbgra[shadow + 3] > 0 && pbgra[shadow + 3] < 128);

    // Zero or mismatched canvas dimensions must safely no-op without panicking.
    let mut tiny = vec![7u8; 4];
    composite_webcam_pip(
        &mut tiny,
        0,
        1,
        1.0,
        &[1, 2, 3, 255],
        1,
        PipStyle::default(),
        (1.0, 1.0),
        0,
    );
    assert_eq!(tiny, vec![7u8; 4]);
    render_preview_pbgra(&mut tiny, 4, 1.0, None, PipStyle::default(), 0);
    assert_eq!(tiny, vec![7u8; 4]);
}
