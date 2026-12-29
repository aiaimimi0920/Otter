//! Deterministic replay. Isolate the process when measuring global leases.
use super::*;
use std::time::Instant;

#[test]
fn archived_strip_preserves_every_color_and_normalizes_undefined_alpha() {
    use crate::long_capture::{archive, panoramic_compose::Raster};
    let stop = AtomicBool::new(false);
    let (w, h) = (301, 143);
    let mut bytes = crop_world(0, 0, w, h).bytes().to_vec();
    for (i, p) in bytes.chunks_exact_mut(4).enumerate() {
        p[3] = i as u8;
    }
    let tile = Frame::new(w, h, bytes.clone().into()).unwrap();
    let mut frames: Vec<_> = (0..5)
        .map(|i| SpatialFrame {
            x: -13,
            y: i * i64::from(h),
            frame: tile.clone(),
        })
        .collect();
    archive::freeze(&mut frames, false, &AtomicBool::new(true));
    assert!(frames[0].frame.archive.is_none());
    frames.push(SpatialFrame {
        x: -13,
        y: 5 * i64::from(h),
        frame: tile,
    });
    archive::freeze(&mut frames, false, &stop);
    assert!(frames[1].frame.archive.is_some());
    assert!(frames[2..].iter().all(|f| f.frame.archive.is_none()));
    frames.pop();
    assert!(frames[0].frame.archive.is_some());
    let mask = StickyMask::empty();
    let plan = Raster::new(
        &frames,
        &mask,
        PanoramicCropMode::FullEnvelopeTransparent,
        &stop,
    )
    .unwrap();
    for p in bytes.chunks_exact_mut(4) {
        p[3] = 255;
    }
    let (image, missing) = plan.compose_with_missing(&stop).unwrap();
    assert_eq!(missing, 0);
    assert!(image.pixels[..] == bytes.repeat(5));
    let mut rows = bytes.chunks_exact(w as usize * 4).cycle();
    let mut count = 0;
    plan.rows(&stop, |row| {
        assert!(row == rows.next().unwrap(), "row {count}");
        count += 1;
        Ok::<_, ()>(())
    })
    .unwrap()
    .unwrap();
    assert_eq!(count, h * 5);
}

#[test]
fn filled_strip_export_and_minimap_match_unfilled_continuous_page() {
    use crate::long_capture::panoramic_compose::{render_minimap, Raster};
    let stop = AtomicBool::new(false);
    let measure = std::env::var_os("OTTER_STRIP_BENCH").is_some();
    let (w, h, count) = if measure {
        (1024, 384, 31)
    } else {
        (128, 80, 7)
    };
    let tile = crop_world(0, 0, w, h);
    let frames: Vec<_> = (0..count)
        .map(|i| SpatialFrame {
            x: -11,
            y: i64::from(i * h / 2) - 37,
            frame: tile.clone(),
        })
        .collect();
    let mask = StickyMask::empty();
    let plan = Raster::new(
        &frames,
        &mask,
        PanoramicCropMode::FullEnvelopeBackgroundFill,
        &stop,
    )
    .unwrap();
    let (expected, missing) = Raster::new(
        &frames,
        &mask,
        PanoramicCropMode::FullEnvelopeTransparent,
        &stop,
    )
    .unwrap()
    .compose_with_missing(&stop)
    .unwrap();
    assert_eq!(missing, 0);
    for _ in 0..if measure { 5 } else { 1 } {
        let t = Instant::now();
        let mut rows = expected.pixels.chunks_exact(w as usize * 4);
        plan.rows(&stop, |row| {
            assert!(row == rows.next().unwrap());
            Ok::<_, ()>(())
        })
        .unwrap()
        .unwrap();
        assert!(rows.next().is_none());
        let stream = t.elapsed();
        let t = Instant::now();
        let n = if measure { 100 } else { 1 };
        for _ in 0..n {
            let map = render_minimap(&frames, &mask, (-11, -37, w, h), false, &stop).unwrap();
            assert_eq!(map.coverage_pct, 100);
            assert!(map
                .exposure
                .grid
                .iter()
                .all(|s| *s == crate::long_capture::panoramic_compose::Evidence::Exposed));
            let (mw, mh) = (map.image.width, map.image.height);
            for (x, y) in [(0, 0), (mw / 2, mh / 2), (mw - 1, mh - 1)] {
                let sy = (2 * y + 1) * expected.height / (2 * mh);
                let sx = (2 * x + 1) * w / (2 * mw);
                let j = ((sy / (h / 2)).saturating_sub(1)).min(count - 1);
                let src = ((sy - j * h / 2) * w + sx) as usize * 4;
                let dst = (y * mw + x) as usize * 4;
                assert_eq!(&map.image.pixels[dst..dst + 3], &tile.bytes()[src..src + 3]);
            }
        }
        if measure {
            eprintln!("strip={stream:?} minimap={:?}", t.elapsed() / n);
        }
    }
}

#[test]
fn filled_strip_keeps_unseen_rows_on_reversed_discontinuous_page() {
    use crate::long_capture::panoramic_compose::{render_minimap, Evidence, Raster};
    let stop = AtomicBool::new(false);
    let frames = [60, -80].map(|y| SpatialFrame {
        x: -11,
        y,
        frame: crop_world(0, 0, 128, 80),
    });
    let mask = StickyMask::empty();
    let plan = Raster::new(
        &frames,
        &mask,
        PanoramicCropMode::FullEnvelopeBackgroundFill,
        &stop,
    )
    .unwrap();
    let (expected, missing) = plan.compose_with_missing(&stop).unwrap();
    assert_eq!(missing, 60 * 128);
    let mut rows = expected.pixels.chunks_exact(128 * 4);
    plan.rows(&stop, |row| {
        assert!(row == rows.next().unwrap());
        assert!(row.chunks_exact(4).all(|p| p[3] == 255));
        Ok::<_, ()>(())
    })
    .unwrap()
    .unwrap();
    assert!(rows.next().is_none());
    let map = render_minimap(&frames, &mask, (-11, -80, 128, 80), false, &stop).unwrap();
    let grid = &map.exposure.grid;
    assert_eq!(grid[0], Evidence::Exposed);
    assert_eq!(grid[grid.len() / 2], Evidence::Unseen);
    assert_eq!(grid.last(), Some(&Evidence::Exposed));
}

#[test]
fn zoom_samples_visible_original_pixels_without_changing_coverage_or_output() {
    use crate::long_capture::panoramic_compose::PreviewZoom;
    let cancel = AtomicBool::new(false);
    let frame = |x, y| crop_world(500 + x, 500 + y, 521, 263);
    let mut s = PanoramicSession::new(
        frame(0, 0),
        LongCapturePrefs {
            last_mode: LongCaptureMode::Panoramic2D,
            ..Default::default()
        },
        OutputTarget::Capture,
    )
    .unwrap();
    for (x, y) in [(0, 80), (0, 160), (-90, 160), (-90, 80)] {
        assert_eq!(
            s.append(frame(x, y), &cancel).unwrap(),
            SpatialAppend::Added {
                x: x.into(),
                y: y.into()
            }
        );
    }
    let original = s.compose(&cancel).unwrap();
    let base = s.preview_minimap(&cancel).unwrap();
    assert!(base.detail.is_none());
    for (percent, stage, size, offset) in [
        (100, [521, 343], [521, 343], [0, 40]),
        (50, [600, 400], [306, 212], [0, 0]),
        (200, [611, 423], [611, 423], [0, 0]),
    ] {
        let request = PreviewZoom { percent, stage };
        let map = s.preview_detail(Some(request), &cancel).unwrap();
        assert_eq!(map.exposure.grid, base.exposure.grid);
        assert_eq!(map.max_rect, base.max_rect);
        assert_eq!(map.active_viewport, base.active_viewport);
        assert_eq!(map.image.pixels, base.image.pixels);
        let detail = map.detail.unwrap();
        assert_eq!((detail.window.size, detail.window.offset), (size, offset));
        if percent == 100 {
            let src = frame(-90, 80);
            assert_eq!(&detail.pixels[40 * 521 * 4..303 * 521 * 4], src.bytes());
        }
    }
    assert_eq!(s.compose(&cancel).unwrap().pixels, original.pixels);
}

#[test]
fn cold_reversals_and_streamed_crops_preserve_pixels_and_abort_early() {
    let cancel = AtomicBool::new(false);
    let prefs = LongCapturePrefs {
        last_mode: LongCaptureMode::Panoramic2D,
        ..Default::default()
    };
    let frame = |x, y| crop_world(x + 600, y + 600, 321, 219);
    let mut session = PanoramicSession::new(frame(0, 0), prefs, OutputTarget::Capture).unwrap();
    for (x, y) in [
        (-91, 0),
        (-182, 0),
        (-273, 0),
        (-273, -64),
        (-273, -128),
        (-182, -128),
        (-91, -128),
        (0, -128),
        (0, -64),
        (0, 0),
        (0, 64),
    ] {
        assert_eq!(
            session.append(frame(x, y), &cancel).unwrap(),
            SpatialAppend::Added {
                x: x.into(),
                y: y.into()
            }
        );
    }
    for item in &session.frames {
        assert_eq!(
            item.frame.contiguous(&cancel).unwrap().bytes(),
            frame(item.x as i32, item.y as i32).bytes()
        );
    }
    for mode in [
        PanoramicCropMode::MaxCompleteRect,
        PanoramicCropMode::FullEnvelopeTransparent,
        PanoramicCropMode::FullEnvelopeBackgroundFill,
    ] {
        session.set_crop_mode(mode);
        let plan = session.raster(&cancel).unwrap();
        let (image, missing) = plan.compose_with_missing(&cancel).unwrap();
        assert_eq!(
            missing,
            if mode == PanoramicCropMode::MaxCompleteRect {
                0
            } else {
                273 * 64
            }
        );
        let mut data = Vec::new();
        plan.rows(&cancel, |row| {
            data.extend_from_slice(row);
            Ok::<_, ()>(())
        })
        .unwrap()
        .unwrap();
        assert_eq!(data, &*image.pixels);
        let mut count = 0;
        assert_eq!(
            plan.rows(&cancel, |_| {
                count += 1;
                Err("full")
            })
            .unwrap(),
            Err("full")
        );
        assert_eq!(count, 1);
        assert_eq!(
            plan.rows(&cancel, |_| {
                cancel.store(true, Ordering::Release);
                Ok::<_, ()>(())
            }),
            Err(Error::Cancelled)
        );
        cancel.store(false, Ordering::Release);
    }
}

#[test]
fn stroke_crossing_band_boundary_uses_one_exposure_in_both_directions() {
    for vertical in [true, false] {
        for backwards in [true, false] {
            let frame = |offset: i64, value: u8| {
                let mut pixels = [255u8; 4].repeat(128 * 128);
                for y in 0..128 {
                    for x in 0..128 {
                        let (along, cross) = if vertical { (y, x) } else { (x, y) };
                        let boundary = if backwards { 64 } else { 128 };
                        if (boundary - 6..boundary + 6).contains(&(along as i64 + offset))
                            && (35..43).contains(&cross)
                        {
                            pixels[(y * 128 + x) * 4..(y * 128 + x) * 4 + 3].fill(value);
                        }
                    }
                }
                SpatialFrame {
                    x: if vertical { 0 } else { offset },
                    y: if vertical { offset } else { 0 },
                    frame: Frame::new(128, 128, pixels.into()).unwrap(),
                }
            };
            let frames = [
                frame(if backwards { 64 } else { 0 }, 50),
                frame(if backwards { 0 } else { 64 }, 60),
            ];
            let stop = AtomicBool::new(false);
            let empty = StickyMask::empty();
            let plan = crate::long_capture::panoramic_compose::Raster::new(
                &frames,
                &empty,
                PanoramicCropMode::FullEnvelopeTransparent,
                &stop,
            )
            .unwrap();
            let (image, _) = plan.compose_with_missing(&stop).unwrap();
            let mut streamed = Vec::new();
            plan.rows(&stop, |r| {
                streamed.extend_from_slice(r);
                Ok::<_, ()>(())
            })
            .unwrap()
            .unwrap();
            assert_eq!(streamed, &*image.pixels);
            let ink: Vec<_> = streamed.chunks_exact(4).filter(|p| p[0] != 255).collect();
            assert_eq!(ink.len(), 8 * 12);
            assert!(ink.iter().all(|p| p[0] == 60));
        }
    }
}

#[test]
fn hard_pair_requires_distributed_support_and_independent_third_frame() {
    let cancel = AtomicBool::new(false);
    let a = crop_world(0, 0, 320, 210);
    let b = crop_world(0, 54, 320, 210);
    let mut bytes = crop_world(0, 108, 320, 210).bytes().to_vec();
    for (i, p) in bytes.chunks_exact_mut(4).enumerate() {
        if (117..156).contains(&(i / 320)) {
            p[..3].fill(21);
        } else if i % 320 >= 32 {
            for c in &mut p[..3] {
                *c = c.saturating_add(4);
            }
        }
    }
    let c = Frame::new(320, 210, bytes.into()).unwrap();
    let search = Search {
        prior: None,
        animation: None,
        velocity: (0, 54),
        axis: Some(Axis::Vertical),
        auto: true,
        movement: (0, 0),
    };
    assert_eq!(
        register(&b, &c, None, search, None, &cancel).unwrap(),
        PanoramicMatch::Rejected(crate::long_capture::ApproximateMatch::NoOverlap)
    );
    let mut session =
        PanoramicSession::new(a, LongCapturePrefs::default(), OutputTarget::Capture).unwrap();
    session.append(b, &cancel).unwrap();
    assert_eq!(session.detected_axis(), Some(Axis::Vertical));
    let first = session.frames[0].frame.clone();
    session.frames[0].frame = crop_world(0, 7, 320, 210);
    assert!(matches!(
        session.append(c.clone(), &cancel).unwrap(),
        SpatialAppend::Rejected(_)
    ));
    assert_eq!((session.position(), session.frame_count()), ((0, 54), 2));
    session.frames[0].frame = first;
    assert_eq!(
        session.append(c, &cancel).unwrap(),
        SpatialAppend::Added { x: 0, y: 108 }
    );
}

#[test]
fn replay_cost_and_pixel_oracle() {
    let mut sizes = vec![(320, 210, 63)];
    if std::env::var_os("OTTER_CAPTURE_BENCH").is_some() {
        sizes.extend([
            (320, 210, 200),
            (1920, 1080, 63),
            (2560, 1440, 24),
            (3840, 2160, 13),
        ]);
    }
    for (w, h, n) in sizes {
        for snake in [false, true] {
            if snake && w > 320 {
                continue;
            }
            let cancel = AtomicBool::new(false);
            let before = crate::pixels::used();
            let prefs = LongCapturePrefs {
                last_mode: if snake {
                    LongCaptureMode::Panoramic2D
                } else {
                    LongCaptureMode::Auto1D
                },
                crop_mode: PanoramicCropMode::FullEnvelopeTransparent,
                ..Default::default()
            };
            let mut s = PanoramicSession::new(crop_world(0, 0, w, h), prefs, OutputTarget::Capture)
                .unwrap();
            let mut times = [Vec::new(), Vec::new(), Vec::new()];
            let mut peak = 0;
            for i in 1..n {
                let (x, y) = if snake {
                    let col = if i / 7 % 2 == 0 { i % 7 } else { 6 - i % 7 };
                    (col * 96, i / 7 * 63)
                } else {
                    (0, i * (h as i32 * 3 / 10))
                };
                let start = Instant::now();
                let frame = crop_world(x, y, w, h);
                times[0].push(start.elapsed().as_micros());
                let start = Instant::now();
                let got = s.append(frame, &cancel).unwrap();
                times[1].push(start.elapsed().as_micros());
                assert_eq!(
                    got,
                    SpatialAppend::Added {
                        x: x.into(),
                        y: y.into()
                    },
                    "{w}x{h} snake={snake} frame={i}"
                );
                let start = Instant::now();
                let map = s.preview_minimap(&cancel).unwrap();
                times[2].push(start.elapsed().as_micros());
                assert_eq!(map.frame_count, i as usize + 1);
                peak = peak.max(crate::pixels::used().saturating_sub(before));
            }
            let retained = crate::pixels::used().saturating_sub(before);
            let start = Instant::now();
            let out = s.compose(&cancel).unwrap();
            let compose = start.elapsed().as_micros();
            let stats = times.map(|mut t| {
                t.sort_unstable();
                (t[t.len() / 2], t[t.len() * 95 / 100])
            });
            eprintln!("replay {w}x{h} n={n} snake={snake} source/append/preview_us_p50_p95={stats:?} compose_us={compose} retained={retained} sampled_peak={peak} with_output={}",crate::pixels::used().saturating_sub(before));
            let rows = if snake {
                (n - 1) / 7 * 63
            } else {
                (n - 1) * (h as i32 * 3 / 10)
            };
            assert_eq!(
                (out.width, out.height),
                (w + if snake { 576 } else { 0 }, h + rows as u32)
            );
            for (i, p) in out.pixels.chunks_exact(4).enumerate() {
                let x = (i % out.width as usize) as i32;
                let y = (i / out.width as usize) as i32;
                let [b, g, r] = board_pixel(x, y);
                let gap = snake && n == 200 && y >= rows - 63 + h as i32 && x >= w as i32 + 3 * 96;
                assert_eq!(p, if gap { [0; 4] } else { [b, g, r, 255] }, "{x},{y}");
            }
        }
    }
}
