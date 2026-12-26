//! A ticker moves within the page, not instead of the page. Check whole exposures.
use super::*;

const W: u32 = 480;
const H: u32 = 320;

#[path = "long_capture_carousel_margin_tests.rs"]
mod margins;

fn page(top: u32, phase: u32, start: u32, dock: Option<u32>) -> Frame {
    let mut pixels = vec![255; (W * H * 4) as usize];
    for y in 0..H {
        let row = top + y;
        for x in 0..W {
            let color = if (14..293).contains(&x) && (start..start + 151).contains(&row) {
                match phase {
                    0 => [159; 3], // a faded transition
                    n => board_pixel(x as i32 + 700, (row + 23 * n) as i32),
                }
            } else if x < 301 {
                if row % 19 < 10 && x > 12 && x < 160 + row / 19 * 17 % 135 {
                    board_pixel(x as i32, row as i32)
                } else {
                    [255; 3]
                }
            } else {
                let line = y + top.min(dock.unwrap_or(top));
                if dock.is_some()
                    && (330..395 + line / 21 % 7 * 11).contains(&x)
                    && line < H
                    && line % 21 < 10
                    && (line * 31 + x * 17) % 23 < 10
                {
                    [150, 90, 30]
                } else {
                    [255; 3]
                }
            };
            let i = ((y * W + x) * 4) as usize;
            pixels[i..i + 3].copy_from_slice(&color);
        }
    }
    Frame::new(W, H, pixels.into()).unwrap()
}

#[test]
fn still_page_does_not_follow_a_scrolling_ticker() {
    let stop = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        page(0, 1, 82, Some(0)),
        Default::default(),
        OutputTarget::Capture,
    )
    .unwrap();
    for phase in [2, 4, 0, 3] {
        assert_eq!(
            s.append(page(0, phase, 82, Some(0)), &stop).unwrap(),
            SpatialAppend::Duplicate
        );
        assert_eq!(
            (s.position(), s.frame_count(), s.detected_axis()),
            ((0, 0), 1, None)
        );
    }
    assert_eq!(
        s.append(page(67, 4, 82, Some(0)), &stop).unwrap(),
        SpatialAppend::Added { x: 0, y: 67 }
    );
}

#[test]
fn faded_first_card_can_settle_without_advancing_the_capture() {
    let stop = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        page(0, 0, 82, Some(0)),
        Default::default(),
        OutputTarget::Capture,
    )
    .unwrap();
    assert_eq!(s.status().refinements, 0);
    for phase in [2, 0] {
        assert_eq!(
            s.append(page(0, phase, 82, Some(0)), &stop).unwrap(),
            SpatialAppend::Duplicate
        );
        assert_eq!((s.frame_count(), s.position()), (1, (0, 0)));
        assert_eq!(s.status().refinements, 1);
        assert!(&*s.compose(&stop).unwrap().pixels == page(0, 2, 82, Some(0)).bytes());
    }
}

#[test]
fn a_static_column_alone_does_not_prove_the_page_stood_still() {
    let stop = AtomicBool::new(false);
    let first = page(0, 1, 82, Some(0));
    let mut pixels = first.bytes().to_vec();
    for y in 0..H {
        for x in 0..301 {
            let p = ((y * W + x) * 4) as usize;
            pixels[p..p + 3].copy_from_slice(&board_pixel(x as i32 + 3000, y as i32 + 4000));
        }
    }
    let mut s = PanoramicSession::new(first, Default::default(), OutputTarget::Capture).unwrap();
    let other = Frame::new(W, H, pixels.into()).unwrap();
    assert!(matches!(
        s.append(other, &stop).unwrap(),
        SpatialAppend::Rejected(_)
    ));
    assert_eq!((s.frame_count(), s.position()), (1, (0, 0)));
}

fn reversed(top: u32, phase: u32, transpose: bool) -> Frame {
    let input = page(top, phase, 205, None);
    if !transpose {
        return input;
    }
    let mut pixels = Vec::with_capacity(input.bytes().len());
    for x in 0..W {
        for y in 0..H {
            pixels.extend_from_slice(&input.run(x, y)[..4]);
        }
    }
    Frame::new(H, W, pixels.into()).unwrap()
}

#[test]
fn clipped_ticker_cannot_advance_a_still_page() {
    let stop = AtomicBool::new(false);
    for (top, transpose) in [(0, false), (252, false), (0, true), (252, true)] {
        let mut s = PanoramicSession::new(
            reversed(top, 1, transpose),
            Default::default(),
            OutputTarget::Capture,
        )
        .unwrap();
        for phase in [2, 5] {
            assert_eq!(
                s.append(reversed(top, phase, transpose), &stop).unwrap(),
                SpatialAppend::Duplicate,
                "top={top} transpose={transpose} phase={phase}"
            );
            assert_eq!(
                (s.frame_count(), s.position(), s.detected_axis()),
                (1, (0, 0), None)
            );
        }
    }
}

// A dense moving text column beneath a much sparser row of page controls.
// On the first step both the page and the ticker have an exact translation.
fn comments(top: u32, shift: u32, start: u32) -> Frame {
    let mut pixels = vec![255; (W * H * 4) as usize];
    for y in 0..H {
        let row = y + top;
        for x in 0..W {
            let color = if (start..start + 145).contains(&row) {
                let line = row - start + shift;
                if (12..130).contains(&x) && line % 46 < 34 {
                    board_pixel(x as i32, (700 + line) as i32)
                } else if (8..329).contains(&x) && line % 46 < 39 {
                    [245; 3]
                } else {
                    [255; 3]
                }
            } else if x < 330 && x % 82 < 44 && row % 39 < 9 {
                board_pixel(x as i32, row as i32)
            } else {
                [255; 3]
            };
            let p = ((y * W + x) * 4) as usize;
            pixels[p..p + 3].copy_from_slice(&color);
        }
    }
    Frame::new(W, H, pixels.into()).unwrap()
}

#[test]
fn narrow_comment_motion_cannot_displace_the_chart_or_split_the_vote_bar() {
    let stop = AtomicBool::new(false);
    for (start, shift) in [(205, 43), (225, 6), (239, 43), (249, 12)] {
        let mut s = PanoramicSession::new(
            comments(0, 0, start),
            Default::default(),
            OutputTarget::Capture,
        )
        .unwrap();
        for top in [73, 136, 212, 289] {
            assert_eq!(
                s.append(comments(top, shift, start), &stop).unwrap(),
                SpatialAppend::Added {
                    x: 0,
                    y: top.into()
                },
                "start={start} shift={shift} top={top}"
            );
        }
        let out = s.compose(&stop).unwrap();
        assert_eq!((out.width, out.height), (W, H + 289));
        for top in [0, 289] {
            let expected = comments(top, shift, start);
            let first = (top * W * 4) as usize;
            let actual = &out.pixels[first..first + expected.bytes().len()];
            let diff = actual
                .iter()
                .zip(expected.bytes())
                .position(|(a, b)| a != b);
            assert_eq!(
                diff.map(|i| top + i as u32 / (4 * W)),
                None,
                "start={start} shift={shift}"
            );
        }
    }
}

#[test]
fn reordered_comment_runs_alone_cannot_advance_a_short_crop() {
    let stop = AtomicBool::new(false);
    let frame = |top: u32, phase: u32| {
        let mut pixels = vec![255; (W * H * 4) as usize];
        for y in 0..H {
            for x in 12..166 {
                let row = top + (y + phase) % H;
                let p = ((y * W + x) * 4) as usize;
                pixels[p..p + 3].copy_from_slice(&board_pixel(x as i32, row as i32));
            }
        }
        Frame::new(W, H, pixels.into()).unwrap()
    };
    let mut s =
        PanoramicSession::new(frame(0, 0), Default::default(), OutputTarget::Capture).unwrap();
    assert!(matches!(
        s.append(frame(0, 94), &stop).unwrap(),
        SpatialAppend::Rejected(_)
    ));
    assert_eq!(
        (s.position(), s.frame_count(), s.detected_axis()),
        ((0, 0), 1, None)
    );
    assert!(&*s.compose(&stop).unwrap().pixels == frame(0, 0).bytes());
    assert_eq!(
        s.append(frame(80, 0), &stop).unwrap(),
        SpatialAppend::Added { x: 0, y: 80 }
    );
    // During the retry the wrapped rows have left the viewport. A single
    // remaining run cannot now prove that the page advanced 20 pixels.
    for next in [frame(80, 174), frame(100, 0)] {
        assert!(matches!(
            s.append(next, &stop).unwrap(),
            SpatialAppend::Rejected(_)
        ));
        assert_eq!((s.position(), s.frame_count()), ((0, 80), 2));
    }
    assert_eq!(
        s.append(frame(160, 0), &stop).unwrap(),
        SpatialAppend::Added { x: 0, y: 160 }
    );
}

#[test]
fn ticker_at_last_scroll_speed_cannot_move_the_newly_exposed_link() {
    let stop = AtomicBool::new(false);
    let frame = |top: u32, phase: u32| {
        let mut pixels = vec![255; (W * H * 4) as usize];
        for y in 0..H {
            let row = top + y;
            for x in 12..221 {
                let text = match row {
                    0..342 => row + phase,
                    381..398 if x < 108 => row + 700,
                    421.. if x < 155 => row + 900,
                    _ => continue,
                };
                let i = ((y * W + x) * 4) as usize;
                pixels[i..i + 3].copy_from_slice(&board_pixel(x as i32, text as i32));
            }
        }
        Frame::new(W, H, pixels.into()).unwrap()
    };
    let mut s =
        PanoramicSession::new(frame(0, 0), Default::default(), OutputTarget::Capture).unwrap();
    assert_eq!(
        s.append(frame(94, 0), &stop).unwrap(),
        SpatialAppend::Added { x: 0, y: 94 }
    );
    let before = s.compose(&stop).unwrap();
    assert!(matches!(
        s.append(frame(94, 94), &stop).unwrap(),
        SpatialAppend::Rejected(_) | SpatialAppend::Duplicate
    ));
    assert_eq!((s.position(), s.frame_count()), ((0, 94), 2));
    assert!(*s.compose(&stop).unwrap().pixels == *before.pixels);
    assert_eq!(
        s.append(frame(188, 0), &stop).unwrap(),
        SpatialAppend::Added { x: 0, y: 188 }
    );
}

#[test]
fn reverse_scroll_and_physical_pan_keep_one_whole_slide() {
    let stop = AtomicBool::new(false);
    for (label, transpose, physical) in [
        ("up", false, false),
        ("left", true, false),
        ("crop", false, true),
    ] {
        let xy = |d| if transpose { (d, 0) } else { (0, d) };
        let mut s = PanoramicSession::new(
            reversed(264, 1, transpose),
            Default::default(),
            OutputTarget::Capture,
        )
        .unwrap();
        let mut prior = 264;
        for (top, phase) in [(213, 2), (162, 0), (121, 4), (67, 5), (0, 6)] {
            let step = if physical {
                xy(i64::from(top) - prior)
            } else {
                (0, 0)
            };
            prior = top.into();
            let (x, y) = xy(prior - 264);
            assert_eq!(
                s.append_at(reversed(top, phase, transpose), step, &stop)
                    .unwrap(),
                SpatialAppend::Added { x, y },
                "{label} {top}"
            );
        }
        let out = s.compose(&stop).unwrap();
        assert_eq!(
            (out.width, out.height),
            if transpose {
                (H + 264, W)
            } else {
                (W, H + 264)
            }
        );
        assert!(
            [4, 5].into_iter().any(|phase| {
                let sample = page(121, phase, 205, None);
                (205..356).all(|y| {
                    (14..293).all(|x| {
                        let j = if transpose {
                            x * out.width + y
                        } else {
                            y * W + x
                        } as usize
                            * 4;
                        out.pixels[j..j + 4] == sample.run(x, y - 121)[..4]
                    })
                })
            }),
            "{label}: mixed or faded slide"
        );
    }
}

#[test]
fn partial_then_full_video_uses_one_clear_exposure_and_keeps_the_dock_once() {
    let stop = AtomicBool::new(false);
    for (label, dock, mode) in [
        ("plain", None, LongCaptureMode::Auto1D),
        ("fixed hot list", Some(0), LongCaptureMode::Auto1D),
        (
            "docks between steps",
            Some(36),
            LongCaptureMode::Panoramic2D,
        ),
    ] {
        let prefs = LongCapturePrefs {
            last_mode: mode,
            ..Default::default()
        };
        let mut s =
            PanoramicSession::new(page(0, 2, 205, dock), prefs, OutputTarget::Capture).unwrap();
        for (top, phase) in [
            (67, 0),
            (121, 3),
            (162, 4),
            (213, 6),
            (264, 7),
            (340, 8),
            (420, 9),
        ] {
            assert_eq!(
                s.append(page(top, phase, 205, dock), &stop).unwrap(),
                SpatialAppend::Added {
                    x: 0,
                    y: top.into()
                },
                "{label} {top}"
            );
        }
        let out = s.compose(&stop).unwrap();
        assert_eq!((out.width, out.height), (W, H + 420));
        let mut expected = Vec::new();
        for top in [0, H, 2 * H] {
            expected.extend_from_slice(page(top, 3, 205, dock.map(|_| u32::MAX)).bytes());
        }
        expected.truncate(out.pixels.len());
        // Both fully visible, sharp phases are valid; never splice their rows.
        let intact = |phase| {
            let img = page(121, phase, 205, dock);
            (205..356).all(|y| {
                let range = |y: u32| ((y * W + 14) * 4) as usize..((y * W + 293) * 4) as usize;
                out.pixels[range(y)] == img.bytes()[range(y - 121)]
            })
        };
        assert!(intact(3) || intact(4), "{label}: mixed or faded carousel");
        for (i, p) in out.pixels.chunks_exact(4).enumerate() {
            let (x, y) = (i as u32 % W, i as u32 / W);
            if !(14..293).contains(&x) || !(205..356).contains(&y) {
                assert_eq!(p, &expected[i * 4..i * 4 + 4], "{label} {x},{y}");
            }
        }
        let mut streamed = Vec::new();
        s.raster(&stop)
            .unwrap()
            .rows(&stop, |row| {
                streamed.extend_from_slice(row);
                Ok::<_, ()>(())
            })
            .unwrap()
            .unwrap();
        assert!(streamed == &*out.pixels);
        let map = s.preview_minimap(&stop).unwrap().image;
        for (i, p) in map.pixels.chunks_exact(4).enumerate() {
            let x = (2 * (i as u32 % map.width) + 1) * W / (2 * map.width);
            let y = (2 * (i as u32 / map.width) + 1) * out.height / (2 * map.height);
            let j = ((y * W + x) * 4) as usize;
            assert_eq!(p, &out.pixels[j..j + 4], "{label} preview {x},{y}");
        }
    }
}
