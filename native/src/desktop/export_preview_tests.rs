use super::*;
use std::time::{Duration, Instant};

#[test]
fn export_current_pin_zoom_preview_retires_cache_and_restores_original() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    let mut preview = Preview::new(source());
    settle_thumbnail(&mut preview);
    let old = preview.cache.clone();
    let request = crate::desktop::export::zoom::Request {
        snapshot: otter_core::export_zoom_policy::PinZoomSnapshot {
            natural_size: (2, 2),
            display_size: (16, 16),
            pixel_view: Default::default(),
        },
        bake_grid: false,
    };
    preview.zoom(Some(request));
    assert!(!Arc::ptr_eq(&old, &preview.cache));
    assert!(preview.thumbnail.is_none());
    assert_eq!(preview.extent(), Some((16, 16)));
    let scaled = crate::desktop::export::decode_png(finish(&mut preview).to_vec());
    assert_eq!((scaled.width, scaled.height), (16, 16));
    assert!(preview.estimated_bytes.is_some_and(|n| n > 0));
    preview.zoom(None);
    let restored = crate::desktop::export::decode_png(finish(&mut preview).to_vec());
    assert_eq!((restored.width, restored.height), (2, 2));
    assert_eq!(restored.pixels, source().image.pixels);
    assert_eq!(preview.estimated_bytes, None);
}

fn source() -> Source {
    Source {
        image: crate::desktop::image::Image {
            width: 2,
            height: 2,
            pixels: vec![0, 0, 64, 128].repeat(4).into(),
        },
        editor: Default::default(),
        opacity: 1.,
        style: Default::default(),
    }
}

fn finish(preview: &mut Preview) -> crate::pixels::Pixels {
    settle_thumbnail(preview);
    preview.draft().encode(&false.into()).unwrap()
}

fn settle_thumbnail(preview: &mut Preview) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while preview.poll() {
        assert!(Instant::now() < deadline, "preview did not settle");
        std::thread::yield_now();
    }
    preview.result.as_ref().unwrap().as_ref().unwrap();
}

fn region_changed(
    marked: &Image,
    clean: &Image,
    xs: std::ops::Range<usize>,
    ys: std::ops::Range<usize>,
) -> bool {
    assert_eq!((marked.width, marked.height), (clean.width, clean.height));
    ys.into_iter().any(|y| {
        let row = y * marked.width as usize;
        let span = (row + xs.start) * 4..(row + xs.end) * 4;
        marked.pixels[span.clone()] != clean.pixels[span]
    })
}

#[test]
fn nested_preview_and_committed_png_use_the_same_dynamic_watermark_instant() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    let mut src = source();
    src.image = Image {
        width: 360,
        height: 72,
        pixels: [37, 51, 79, 255].repeat(360 * 72).into(),
    };
    let mut preview = Preview::new(src);
    preview.clock = Arc::new(Clock::fixed("2001-02-03", "04:05:06", "981173106987"));
    let no_app = || panic!("time placeholders must not resolve source metadata");
    let mut mark = super::super::Mark {
        enabled: true,
        size: 12,
        pattern: "2001-02-03 04:05:06 981173106987".into(),
        ..Default::default()
    };
    preview.mark(&mark, &no_app);
    let reference = crate::desktop::export::decode_png(finish(&mut preview).to_vec());
    assert!(reference.pixels != preview.source.image.pixels);

    let mut nested = preview.fork();
    mark.pattern = "{date} {time} {timestamp}".into();
    nested.mark(&mark, &no_app);
    settle_thumbnail(&mut nested);
    assert!(nested.thumbnail.as_ref().unwrap().pixels == reference.pixels);
    preview.mark(&mark, &no_app);
    settle_thumbnail(&mut preview);
    assert!(preview.thumbnail.as_ref().unwrap().pixels == reference.pixels);

    let path = crate::test_temp_root().join(format!("otter-draft-clock-{:?}.png", unsafe {
        windows::Win32::System::Com::CoCreateGuid().unwrap()
    }));
    super::super::Choice {
        split: None,
        replace: None,
        format: preview.desired,
        draft: preview.draft(),
        path: path.clone(),
    }
    .commit()
    .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(crate::desktop::export::decode_png(bytes).pixels == reference.pixels);
}

#[test]
fn quality_changes_reuse_pending_and_ready_previews_but_encode_the_selected_quality() {
    let mut src = source();
    src.image = Image {
        width: 64,
        height: 48,
        pixels: (0..64 * 48)
            .flat_map(|i| {
                if i == 0 {
                    [0; 4]
                } else {
                    [(i * 13) as u8, (i * 61) as u8, (i * 91) as u8, 255]
                }
            })
            .collect::<Vec<_>>()
            .into(),
    };
    let mut preview = Preview::new(src);
    for (low, high, matte) in [
        (Format::Jpeg(14), Format::Jpeg(96), [255, 255, 255, 255]),
        (
            Format::WebpLossy(14),
            Format::WebpLossy(96),
            [36, 28, 24, 255],
        ),
    ] {
        preview.request(low);
        assert!(preview.poll());
        let stop = preview.job.as_ref().unwrap().1.clone();
        preview.request(high);
        assert!(
            !stop.load(Ordering::Acquire),
            "quality alone cancelled {low:?}"
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        while !preview.job.as_ref().unwrap().2.is_finished() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(
            !preview.poll(),
            "discarded the in-flight thumbnail for {high:?}"
        );
        let cached = preview.thumbnail.as_ref().unwrap().pixels.clone();
        assert_eq!(&cached[..4], &matte);
        let high_draft = preview.draft();
        preview.request(low);
        assert!(!preview.poll());
        assert!(preview
            .thumbnail
            .as_ref()
            .unwrap()
            .pixels
            .same_storage(&cached));
        let low_draft = preview.draft();
        assert_eq!((low_draft.format, high_draft.format), (low, high));
        let stop = AtomicBool::new(false);
        assert!(high_draft.encode(&stop).unwrap() != low_draft.encode(&stop).unwrap());
    }
}

#[test]
fn badge_preview_matches_encoded_contrast_on_light_dark_and_busy_backgrounds() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    for mode in [0, 1, 2] {
        let mut src = source();
        let mut pixels = Vec::new();
        for i in 0..192 * 96 {
            let v = match mode {
                0 => 255,
                1 => 0,
                _ if (i / 192 + i % 192) % 4 < 2 => 255,
                _ => 0,
            };
            pixels.extend([v, v, v, 255]);
        }
        src.image = Image {
            width: 192,
            height: 96,
            pixels: pixels.into(),
        };
        let mut preview = Preview::new(src);
        let mut mark = super::super::Mark::default();
        assert!(!mark.enabled);
        mark.enabled = true;
        preview.mark(&mark, &|| None);
        let png = finish(&mut preview);
        let out = crate::desktop::export::decode_png(png.to_vec());
        let rendered = preview.thumbnail.as_ref().unwrap();
        assert_eq!(
            rendered.pixels.as_ref(),
            out.pixels.as_ref(),
            "preview/output {mode}"
        );
        let mut bright = 0;
        let mut dark = 0;
        for y in 55..84 {
            for x in 110..178 {
                let v = out.pixels[(y * 192 + x) * 4];
                bright += usize::from(v >= 155);
                dark += usize::from(v <= 100);
            }
        }
        assert!(
            bright > 35 && dark > 35,
            "background {mode}: {bright}/{dark}"
        );
        assert!(
            region_changed(&out, &preview.source.image, 110..178, 55..84),
            "the badge must change the actual background in mode {mode}"
        );
    }
}

#[test]
fn scaled_large_image_badge_preview_matches_downscaled_export_contrast() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    assert!(!super::super::Mark::default().enabled);
    for mode in [0, 1, 2] {
        let mut src = source();
        let mut pixels = Vec::with_capacity(960 * 480 * 4);
        for i in 0..960 * 480 {
            let v = match mode {
                0 => 255,
                1 => 0,
                _ if ((i / 960) / 8 + (i % 960) / 8) % 2 == 0 => 255,
                _ => 0,
            };
            pixels.extend([v, v, v, 255]);
        }
        src.image = Image {
            width: 960,
            height: 480,
            pixels: pixels.into(),
        };
        let mut preview = Preview::new(src);
        let clean_thumbnail = (mode == 2).then(|| {
            settle_thumbnail(&mut preview);
            preview.thumbnail.as_ref().unwrap().clone()
        });
        let mut mark = super::super::Mark::default();
        mark.enabled = true;
        preview.mark(&mark, &|| None);
        let png = finish(&mut preview);
        let out = crate::desktop::export::decode_png(png.to_vec());
        assert_eq!((out.width, out.height), (960, 480));
        let rendered = preview.thumbnail.as_ref().unwrap();
        assert_eq!((rendered.width, rendered.height), (384, 192));
        if mode != 2 {
            let expected = if mode == 0 { 255 } else { 0 };
            assert_eq!(rendered.pixels[0], expected);
            assert_eq!(out.pixels[0], expected);
        }
        let measure = |img: &Image, xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| {
            let (mut bright, mut dark) = (0usize, 0usize);
            for y in ys {
                for x in xs.clone() {
                    let v = img.pixels[(y * img.width as usize + x) * 4];
                    bright += usize::from(v >= 155);
                    dark += usize::from(v <= 100);
                }
            }
            (bright, dark)
        };
        let (pb, pd) = measure(rendered, 300..384, 150..192);
        let (eb, ed) = measure(&out, 750..960, 375..480);
        assert!(pb > 20 && pd > 20, "preview mode {mode}: {pb}/{pd}");
        assert!(eb > 120 && ed > 120, "export mode {mode}: {eb}/{ed}");
        if let Some(clean) = clean_thumbnail {
            assert!(region_changed(rendered, &clean, 300..384, 150..192));
            assert!(region_changed(
                &out,
                &preview.source.image,
                750..960,
                375..480
            ));
        }
    }
}

#[test]
fn large_export_preview_coalesces_style_changes_and_uses_only_the_final_draft() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    use super::super::beautify::{Controls, BACKGROUND, TOGGLE};
    let mut src = source();
    src.image = Image {
        width: 2048,
        height: 1024,
        pixels: [21, 98, 33, 255].repeat(2048 * 1024).into(),
    };
    let mut preview = Preview::new(src);
    let mut controls = Controls::default();
    let cold = Instant::now();
    settle_thumbnail(&mut preview);
    let cold = cold.elapsed();
    let original = preview.thumbnail.as_ref().unwrap().clone();
    assert_eq!((original.width, original.height), (384, 192));
    let start = Instant::now();
    for _ in 0..18 {
        assert!(controls.command(BACKGROUND));
        controls.request(&mut preview).unwrap();
        preview.poll();
    }
    controls.command(TOGGLE);
    controls.request(&mut preview).unwrap();
    controls.command(BACKGROUND);
    controls.request(&mut preview).unwrap();
    let dispatch = start.elapsed();
    settle_thumbnail(&mut preview);
    let last = preview.thumbnail.as_ref().unwrap().clone();
    assert_eq!(preview.before().unwrap().pixels, original.pixels);
    assert_ne!(last.pixels, original.pixels);
    let warm = start.elapsed();
    let final_png = preview.draft().encode(&false.into()).unwrap();
    let actual = crate::desktop::export::decode_png(final_png.to_vec());
    assert_eq!((actual.width, actual.height), (2096, 1072));
    for (x, y) in [(24, 24), (2071, 24), (24, 1047), (2071, 1047)] {
        let at = (y * actual.width as usize + x) * 4;
        assert_eq!(
            &actual.pixels[at..at + 4],
            &[21, 98, 33, 255],
            "preset preserves source corner ({x},{y})"
        );
    }
    let center = |i: &Image| {
        let off = ((i.height / 2 * i.width + i.width / 2) * 4) as usize;
        <[u8; 4]>::try_from(&i.pixels[off..off + 4]).unwrap()
    };
    assert_eq!(center(&last), center(&actual));
    for c in 0..3 {
        assert!(last.pixels[c].abs_diff(actual.pixels[c]) <= 5);
    }
    controls.command(TOGGLE);
    controls.request(&mut preview).unwrap();
    settle_thumbnail(&mut preview);
    assert_eq!(preview.thumbnail.as_ref().unwrap().pixels, original.pixels);
    eprintln!("2048x1024 synthetic: cold={cold:?}, 20 style requests={dispatch:?}, latest thumbnail ready={warm:?}");
}

#[test]
fn beautify_controls_recompute_exact_saved_bytes_without_changing_source() {
    use super::super::beautify::{Controls, TOGGLE};
    let mut controls = Controls::default();
    let mut preview = Preview::new(source());
    let original = finish(&mut preview);
    assert!(controls.command(TOGGLE));
    assert!(!controls.set_ratio("16:0"));
    assert!(controls.set_ratio("32:18"));
    controls.request(&mut preview).unwrap();
    let dir = std::env::temp_dir().join(format!("otter-beautify-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    for fmt in [
        Format::Png,
        Format::Jpeg(85),
        Format::WebpLossless,
        Format::WebpLossy(85),
    ] {
        preview.request(fmt);
        let encoded = finish(&mut preview);
        let image = preview.thumbnail.as_ref().unwrap();
        assert_eq!((image.width, image.height), (96, 54));
        assert_ne!(original, encoded);
        if fmt == Format::Png {
            let size = |index| u32::from_be_bytes(encoded[index..index + 4].try_into().unwrap());
            assert_eq!((size(16), size(20)), (96, 54));
        }
        let path = dir.join(format!("{fmt:?}.{}", fmt.ext()));
        let stop = AtomicBool::new(false);
        crate::session_file_write::Staged::prepare_bytes(&path, encoded.clone(), &stop)
            .unwrap()
            .commit_new(&stop)
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), &*encoded);
        std::fs::remove_file(path).unwrap();
    }
    assert!(controls.command(TOGGLE));
    controls.request(&mut preview).unwrap();
    preview.request(Format::Png);
    assert_eq!(finish(&mut preview), original);
    assert_eq!(
        preview.thumbnail.as_ref().map(|im| (im.width, im.height)),
        Some((2, 2))
    );
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn export_preview_reinstated_format_rejects_old_result_and_new_modal_waits_for_retirement() {
    let mut a = Preview::new(source());
    let first = Format::WebpLossy(25);
    a.request(first);
    // Hold the worker inside an uninterruptible codec step deterministically.
    let (release, wait) = std::sync::mpsc::sync_channel(1);
    let slot = Slot::acquire().unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    let job = otter_core::unwind::spawn_typed_unnamed(move || {
        let _slot = slot;
        wait.recv_timeout(Duration::from_secs(15)).unwrap();
        Err("superseded draft must not surface".to_owned())
    });
    a.job = Some((first, flag.clone(), job));
    a.request(Format::Jpeg(99)); // white matte supersedes the worker
    a.request(first);
    assert!(flag.load(Ordering::Acquire));
    assert!(a.poll() && a.result.is_none());
    release.send(()).unwrap();
    let current = finish(&mut a);
    assert_eq!(&current[8..12], b"WEBP");
    assert_eq!(
        &*current,
        &*a.source.encode(first, &AtomicBool::new(false)).unwrap()
    );

    let old = Slot::acquire().unwrap();
    let (release, wait) = std::sync::mpsc::sync_channel(1);
    let cancel = Arc::new(AtomicBool::new(false));
    a.job = Some((
        first,
        cancel.clone(),
        otter_core::unwind::spawn_typed_unnamed(move || {
            let _slot = old;
            wait.recv_timeout(Duration::from_secs(15)).unwrap();
            Err("closed modal must not surface".to_owned())
        }),
    ));
    drop(a);
    assert!(cancel.load(Ordering::Acquire));
    let mut b = Preview::new(source());
    assert!(b.poll() && b.job.is_none() && b.result.is_none());
    release.send(()).unwrap();
    assert_eq!(&finish(&mut b)[..8], b"\x89PNG\r\n\x1a\n");
}
