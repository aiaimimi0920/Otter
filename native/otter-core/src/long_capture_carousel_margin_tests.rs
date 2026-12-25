//! Short crops whose only shared body is a rolling feed and its narrow margins.
use super::*;

#[test]
fn a_pause_under_the_toolbar_cannot_replace_half_an_exposure() {
    let stop = AtomicBool::new(false);
    let frame = |top, phase| {
        let mut bytes = page(top, phase, 82, None).bytes().to_vec();
        let header = (48 * W * 4) as usize;
        bytes[..header].copy_from_slice(crop_world(1000, 1000, W, 48).bytes());
        Frame::new(W, H, bytes.into()).unwrap()
    };
    let mut s =
        PanoramicSession::new(frame(0, 0), Default::default(), OutputTarget::Capture).unwrap();
    assert_eq!(
        s.append(frame(65, 0), &stop).unwrap(),
        SpatialAppend::Added { x: 0, y: 65 }
    );
    assert!(
        s.sticky_mask().bands.top >= 48,
        "{:?}",
        s.sticky_mask().bands
    );
    let before = s.compose(&stop).unwrap();
    assert_eq!(
        s.append(frame(65, 2), &stop).unwrap(),
        SpatialAppend::Duplicate
    );
    let after = s.compose(&stop).unwrap();
    assert_eq!((s.position(), s.frame_count()), ((0, 65), 2));
    assert!(
        *before.pixels == *after.pixels,
        "only the bottom of the card was refreshed"
    );
}

fn feed(top: u32, phase: u32, lines: &[u32], transpose: bool) -> Frame {
    let mut pixels = vec![255; (W * H * 4) as usize];
    for y in 0..H {
        let row = top + y;
        for x in 0..W {
            let color = if x >= 340 {
                board_pixel(x as i32, y as i32 + 700)
            } else if (9..290).contains(&x) {
                let content = if (240..560).contains(&row) {
                    240 + (row - 240 + phase) % 320
                } else {
                    row
                };
                board_pixel(x as i32, content as i32)
            } else if x < 318 && lines.iter().any(|&v| (v..v + 3).contains(&row)) {
                [254; 3]
            } else {
                [255; 3]
            };
            let i = if transpose { x * H + y } else { y * W + x } as usize * 4;
            pixels[i..i + 3].copy_from_slice(&color);
        }
    }
    let (w, h) = if transpose { (H, W) } else { (W, H) };
    Frame::new(w, h, pixels.into()).unwrap()
}

fn approach(lines: &[u32], transpose: bool, stop: &AtomicBool) -> PanoramicSession {
    let mut s = PanoramicSession::new(
        feed(0, 0, lines, transpose),
        Default::default(),
        OutputTarget::Capture,
    )
    .unwrap();
    for top in [80, 160] {
        let (x, y) = if transpose { (top, 0) } else { (0, top) };
        assert_eq!(
            s.append(feed(top as u32, 0, lines, transpose), stop)
                .unwrap(),
            SpatialAppend::Added { x, y }
        );
    }
    s
}

#[test]
fn faint_container_edges_rescue_a_rotating_overlap_on_both_axes() {
    let stop = AtomicBool::new(false);
    for transpose in [false, true] {
        let lines = [392];
        let mut s = approach(&lines, transpose, &stop);
        let (x, y) = if transpose { (240, 0) } else { (0, 240) };
        let complete = feed(240, 94, &lines, transpose);
        assert_eq!(
            s.append(complete.clone(), &stop).unwrap(),
            SpatialAppend::Added { x, y }
        );
        assert_eq!((s.position(), s.frame_count()), ((x, y), 4));
        for phase in [118, 141, 180, 254, 280, 16] {
            assert_eq!(
                s.append(feed(240, phase, &lines, transpose), &stop)
                    .unwrap(),
                SpatialAppend::Duplicate,
                "stationary container: transpose={transpose}, phase={phase}"
            );
            assert_eq!((s.position(), s.frame_count()), ((x, y), 4));
        }
        let out = s.compose(&stop).unwrap();
        for row in 0..H {
            for col in 9..290 {
                let (u, v) = if transpose { (row, col) } else { (col, row) };
                let i = ((v + y as u32) * out.width + u + x as u32) as usize * 4;
                assert_eq!(
                    &out.pixels[i..i + 4],
                    &complete.run(u, v)[..4],
                    "{transpose} {col},{row}"
                );
            }
        }
    }
}

#[test]
fn rotation_starting_at_rest_does_not_prevent_real_reverse_scroll() {
    let stop = AtomicBool::new(false);
    let lines = [392];
    let mut s = approach(&lines, false, &stop);
    assert_eq!(
        s.append(feed(240, 0, &lines, false), &stop).unwrap(),
        SpatialAppend::Added { x: 0, y: 240 }
    );
    let before = s.compose(&stop).unwrap();
    for phase in [94, 188, 286, 56, 150, 244] {
        assert_eq!(
            s.append(feed(240, phase, &lines, false), &stop).unwrap(),
            SpatialAppend::Duplicate,
            "phase={phase}"
        );
    }
    assert_eq!((s.position(), s.frame_count()), ((0, 240), 4));
    assert!(*s.compose(&stop).unwrap().pixels == *before.pixels);
    assert_eq!(
        s.append(feed(206, 0, &lines, false), &stop).unwrap(),
        SpatialAppend::Added { x: 0, y: 206 }
    );
}

#[test]
fn disagreeing_flanks_or_a_faint_step_at_a_different_speed_do_not_advance() {
    let stop = AtomicBool::new(false);
    for split in [true, false] {
        let mut s = approach(&[392], false, &stop);
        let mut bytes = feed(240, 94, &[399], false).bytes().to_vec();
        if split {
            let other = feed(240, 94, &[392], false);
            for y in 0..H {
                let i = (y * W * 4) as usize;
                bytes[i..i + 36].copy_from_slice(&other.run(0, y)[..36]);
            }
        }
        let next = Frame::new(W, H, bytes.into()).unwrap();
        assert!(
            matches!(s.append(next, &stop).unwrap(), SpatialAppend::Rejected(_)),
            "split={split}"
        );
        assert_eq!((s.position(), s.frame_count()), ((0, 160), 3));
    }
}

#[test]
fn a_repeating_or_missing_border_cannot_confirm_the_last_speed() {
    let stop = AtomicBool::new(false);
    for lines in [&[][..], &[192, 272, 352, 432, 512][..]] {
        let mut s = approach(lines, false, &stop);
        let before = s.compose(&stop).unwrap();
        for _ in 0..6 {
            assert!(matches!(
                s.append(feed(240, 94, lines, false), &stop).unwrap(),
                SpatialAppend::Rejected(_)
            ));
            assert_eq!((s.position(), s.frame_count()), ((0, 160), 3));
        }
        assert!(*s.compose(&stop).unwrap().pixels == *before.pixels);
    }
}

#[test]
fn sparse_links_after_a_clipped_card_survive_a_pause_and_the_next_notch() {
    let stop = AtomicBool::new(false);
    let frame = |top, phase| {
        let src = feed(top, phase, &[374], false);
        let mut bytes = src.bytes().to_vec();
        for y in 0..H {
            let row = y + top;
            if row < 560 {
                continue;
            }
            for x in 9..290 {
                if ((580..596).contains(&row) && (120..154).contains(&x))
                    || ((630..646).contains(&row) && (20..68).contains(&x))
                    || row >= 675
                {
                    continue;
                }
                let i = ((y * W + x) * 4) as usize;
                bytes[i..i + 3].fill(255);
            }
        }
        Frame::new(W, H, bytes.into()).unwrap()
    };
    let mut s = approach(&[374], false, &stop);
    for (top, phase) in [(240, 94), (320, 188), (400, 200)] {
        assert_eq!(
            s.append(frame(top, phase), &stop).unwrap(),
            SpatialAppend::Added {
                x: 0,
                y: top.into()
            },
            "top={top}"
        );
        if top == 320 {
            for j in 1..=6 {
                assert_eq!(
                    s.append(frame(top, phase + j * 31), &stop).unwrap(),
                    SpatialAppend::Duplicate,
                    "pause {j}"
                );
                assert_eq!((s.position(), s.frame_count()), ((0, 320), 5));
            }
        }
    }
    let out = s.compose(&stop).unwrap();
    let expected = frame(400, 200);
    for y in 560..720 {
        let i = (y * W * 4) as usize;
        assert!(
            &out.pixels[i..i + 290 * 4] == &expected.run(0, y - 400)[..290 * 4],
            "row={y}"
        );
    }
}
