//! Check real codec calls, post-disposal restoration and leases retained by old displays.
use super::*;
use crate::anim_frame_store::TRACE;

pub(super) fn compare(bytes: Vec<u8>) {
    let encoded: Pixels = bytes.into_boxed_slice().into_vec().into();
    let direct = Sequence::decode(encoded.clone(), &|| false)
        .unwrap()
        .unwrap();
    let window = Sequence::decode_with_limit(encoded, &|| false, 0)
        .unwrap()
        .unwrap();
    let (interval, capacity, points) = window.checkpoint_plan().unwrap();
    assert_eq!((interval, capacity, points), (16, 16, 3));
    let retained = window.budget.used();
    let old_display = window.replay(22, false, &|| false).unwrap().remove(0).1;
    for (backwards, indices) in [
        (false, (1..=40).collect::<Vec<_>>()),
        (true, (15..40).rev().collect()),
    ] {
        for index in indices {
            TRACE.with_borrow_mut(|t| *t = Some(Vec::new()));
            let result = window.replay(index, backwards, &|| false).unwrap();
            let calls = TRACE.with_borrow_mut(|t| t.take().unwrap());
            let start = if backwards {
                index.saturating_sub(capacity - 1)
            } else {
                index
            };
            let from = start / interval * interval;
            assert_eq!(calls[0], from, "{backwards}/{index}: no prefix decode");
            assert!(calls.len() <= interval - 1 + capacity);
            for (i, frame) in result {
                let expected = direct.frame(i).unwrap();
                assert_eq!(
                    &*frame.pixels, &*expected.pixels,
                    "{backwards}/{index} output {i}"
                );
                assert_eq!(frame.delay_ms, expected.delay_ms);
            }
            assert_eq!(window.budget.used(), retained + old_display.pixels.len());
        }
    }
    assert_eq!(&*old_display.pixels, &*direct.frame(22).unwrap().pixels);
    drop(old_display);
    assert_eq!(window.budget.used(), retained);
    let counter = std::cell::Cell::new(0);
    let cancelled = window.replay(41, false, &|| {
        let n = counter.get();
        counter.set(n + 1);
        n >= 4
    });
    assert_eq!(cancelled.err().unwrap().kind(), io::ErrorKind::Interrupted);
    assert_eq!(window.budget.used(), retained);
    let latest = window.replay(33, false, &|| false).unwrap();
    assert_eq!(&*latest[0].1.pixels, &*direct.frame(33).unwrap().pixels);
}

#[test]
fn anim_checkpoint_three_formats_restore_nonzero_without_decoding_prefix() {
    compare(apng(52));
    compare(webp(52));
    #[cfg(windows)]
    compare(gif(52));
}

fn sized_apng(w: u32, h: u32, count: u32) -> Pixels {
    let mut bytes = vec![];
    let mut encoder = png::Encoder::new(&mut bytes, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(count, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for i in 0..count {
        let color = [i as u8, 1, 2, 255];
        if i == 0 {
            writer
                .write_image_data(&color.repeat((w * h) as usize))
                .unwrap();
            writer.set_frame_dimension(1, 1).unwrap();
        } else {
            // The budget is for full composited canvases, not compressed rectangles.
            // Preserve real dimensions/counts without encoding and decoding 720 MiB
            // of redundant pixels just to exercise checkpoint planning.
            writer.write_image_data(&color).unwrap();
        }
    }
    writer.finish().unwrap();
    bytes.into_boxed_slice().into_vec().into()
}

#[test]
fn anim_checkpoint_real_large_tier_adapts_and_keeps_old_display_leases() {
    // 80 MiB expanded: real >48 MiB tier, not only a test threshold.
    let sequence = Sequence::decode(sized_apng(512, 512, 80), &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(sequence.checkpoint_plan(), Some((16, 16, 4)));
    let retained = sequence.budget.used();
    let frame = sequence.replay(40, false, &|| false).unwrap().remove(0).1;
    let second = frame.clone();
    assert_eq!(sequence.budget.used(), retained + (1 << 20));
    assert_eq!(&frame.pixels[..4], &[2, 1, 40, 255]);
    // Leave space for decoder canvas + PNG scratch + two output frames.
    let pressure = sequence
        .budget
        .scratch(PIXEL_LIMIT - sequence.budget.used() - (3 << 20) - (512 << 10))
        .unwrap();
    let narrowed = sequence.replay(65, false, &|| false).unwrap();
    assert_eq!(narrowed.len(), 2);
    assert_eq!(&narrowed[0].1.pixels[..4], &[2, 1, 65, 255]);
    assert!(sequence.budget.used() <= PIXEL_LIMIT);
    assert!(sequence.replay(70, false, &|| false).is_err());
    drop(narrowed);
    drop(pressure);
    drop(frame);
    assert_eq!(sequence.budget.used(), retained + (1 << 20));
    drop(second);
    assert_eq!(sequence.budget.used(), retained);
}

#[test]
fn anim_checkpoint_high_resolution_increases_interval_or_rejects_without_overcommit() {
    let sequence = Sequence::decode(sized_apng(1024, 1024, 180), &|| false)
        .unwrap()
        .unwrap();
    let (k, window, checkpoints) = sequence.checkpoint_plan().unwrap();
    assert!(k > 16 && window < 16 && checkpoints > 0);
    let result = sequence.replay(170, true, &|| false).unwrap();
    let frame = &result.iter().find(|f| f.0 == 170).unwrap().1;
    assert_eq!(frame.pixels.len(), 1024 * 1024 * 4);
    assert_eq!(&frame.pixels[..4], &[2, 1, 170, 255]);
    assert!(frame.pixels[4..]
        .chunks_exact(4)
        .all(|pixel| pixel == [2, 1, 0, 255]));
    assert!(sequence.budget.used() <= PIXEL_LIMIT);
    // 4K needs nearly 32 MiB per canvas; current + work + checkpoint cannot fit.
    let error = Sequence::decode(sized_apng(3840, 2160, 2), &|| false)
        .err()
        .unwrap();
    assert!(error.to_string().contains("budget"));
}

#[cfg(windows)]
#[test]
fn anim_gif_decode_reuses_the_production_sta_apartment() {
    use windows::Win32::System::Com::*;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
    }
    let sequence =
        Sequence::decode_with_limit(gif(52).into_boxed_slice().into_vec().into(), &|| false, 0)
            .unwrap()
            .unwrap();
    let pixels = sequence
        .replay(2, false, &|| false)
        .unwrap()
        .remove(0)
        .1
        .pixels;
    assert_eq!(&*pixels, &[RED, BLUE].concat());
    // Only owned bytes/checkpoints cross threads; a fresh decoder owns the worker apartment.
    std::thread::spawn(move || {
        let frame = sequence.replay(34, false, &|| false).unwrap().remove(0).1;
        assert_eq!(&*frame.pixels, &[RED, BLUE].concat());
    })
    .join()
    .unwrap();
    unsafe {
        CoUninitialize();
    }
}
