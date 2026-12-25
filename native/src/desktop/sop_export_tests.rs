//! Exercise actual PNG, DirectWrite and file publication boundaries without shell or printer UI.
use super::*;

fn generate(
    dest: Destination,
    doc: &SopDocument,
    dir: &Path,
    stop: &AtomicBool,
) -> Result<Option<Image>> {
    match super::generate(dest, doc, dir, stop)? {
        Prepared::File(file) => file.commit(stop).map(|_| None),
        Prepared::Print(image) => Ok(Some(image)),
        Prepared::Preview(..) => panic!("file output cannot enter the reader"),
    }
}
use otter_core::native_ocr_text::{LineBox, OcrDocument};
use std::io::Write;
use windows::Win32::{Storage::FileSystem::FILE_SHARE_READ, System::Com::CoCreateGuid};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let id = unsafe { CoCreateGuid() }.unwrap();
        let path = crate::test_temp_root().join(format!("sop-export-{id:?}"));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn frame(&self, name: &str, w: u32, h: u32, color: [u8; 4]) {
        let bytes = encode_png_bytes(w, h, &color.repeat((w * h) as usize)).unwrap();
        fs::write(self.0.join(name), bytes).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(crate::temp_root::fixture_directory(&self.0)).unwrap();
    }
}

fn draft() -> SopDocument {
    let mut doc = SopDocument::new("操作指南");
    doc.push(
        "Step",
        "行一\r\n行二",
        "step.png",
        (96, 64),
        (8, 8),
        None,
        StepCropMode::Full,
    )
    .unwrap();
    doc
}

#[test]
fn sop_png_modes_anchor_caption_to_outline_and_separate_only_adjacent_frames() {
    let dir = Fixture::new();
    let stop = AtomicBool::new(false);
    let mut doc = SopDocument::new("Guide");
    let colors = [[40, 50, 60, 255], [240, 245, 250, 255]];
    for (idx, color) in colors.into_iter().enumerate() {
        let name = format!("frame-{idx}.png");
        dir.frame(&name, 640, 320, color);
        doc.push(
            "Choose format",
            "First line\nSecond line",
            name,
            (640, 320),
            (300, 120),
            Some(SopRect {
                x: 270,
                y: 100,
                width: 60,
                height: 40,
            }),
            StepCropMode::Full,
        )
        .unwrap();
    }
    let png = |doc: &SopDocument, name: &str, inline: bool| {
        let path = dir.0.join(name);
        let dest = if inline {
            Destination::Inline(path.clone())
        } else {
            Destination::Png(path.clone())
        };
        generate(dest, doc, &dir.0, &stop).unwrap();
        crate::capture_history::originals::decode_png(&fs::read(path).unwrap()).unwrap()
    };
    let guide = png(&doc, "guide.png", false);
    let inline = png(&doc, "inline.png", true);
    assert_eq!((inline.width, inline.height), (640, 664));
    let rows = |i: usize, n: usize| &inline.pixels[i * 2560..(i + n) * 2560];
    let line = &rows(328, 1)[..4];
    assert!(rows(328, 8).chunks_exact(4).all(|p| p == line));
    for y in [320, 336] {
        let pad = &rows(y, 1)[..4];
        assert!(pad[1].abs_diff(line[1]) > 100);
        assert!(rows(y, 8).chunks_exact(4).all(|p| p == pad));
    }
    for (i, color) in colors.iter().enumerate() {
        let frame = rows(i * 344, 320);
        assert_eq!(&frame[..4], color);
        assert_eq!(&frame[frame.len() - 4..], color);
        let outline = render(&dir.0, &doc.steps[i], 0, None, &stop).unwrap();
        // Plenty of room at the right of this control. Preserve its interior and stroke.
        let pixel = |x: usize, y: usize| (y * 640 + x) * 4;
        for y in 95..145 {
            let span = pixel(265, y)..pixel(335, y);
            assert!(frame[span.clone()] == outline.pixels[span]);
        }
        assert!(frame[pixel(335, 120)..pixel(350, 120)]
            .chunks_exact(4)
            .any(|p| p != color));
        assert!(frame[240 * 2560..] == outline.pixels[240 * 2560..]);
    }
    doc.steps[0].serial = Some(87);
    let numbered = png(&doc, "numbered.png", true);
    assert_ne!(
        &inline.pixels[..320 * 640 * 4],
        &numbered.pixels[..320 * 640 * 4]
    );
    assert_eq!(
        &inline.pixels[320 * 640 * 4..],
        &numbered.pixels[320 * 640 * 4..]
    );
    let other = png(&doc, "other.png", false);
    // Changing the serial may affect only the external heading above the first image.
    let stride = guide.width as usize * 4;
    let first = guide
        .pixels
        .chunks_exact(stride)
        .position(|row| row[stride / 2..stride / 2 + 4] == colors[0])
        .unwrap()
        * stride;
    assert_ne!(&guide.pixels[..first], &other.pixels[..first]);
    assert!(&guide.pixels[first..] == &other.pixels[first..]);
}

#[test]
fn sop_full_guide_print_and_png_retain_every_frame_in_order() {
    let dir = Fixture::new();
    let colors = [[43, 87, 161, 255], [119, 44, 91, 255]];
    dir.frame("a.png", 560, 340, colors[0]);
    dir.frame("b.png", 560, 340, colors[1]);
    let mut doc = SopDocument::new("64 步演示");
    for n in 0..MAX_SOP_STEPS {
        let name = if n % 2 == 0 { "a.png" } else { "b.png" };
        doc.push(
            format!("操作 {}", n + 1),
            "第一行说明\n第二行说明",
            name,
            (560, 340),
            (32, 30),
            None,
            StepCropMode::Focus,
        )
        .unwrap();
    }
    let stop = AtomicBool::new(false);
    let image = generate(Destination::Print, &doc, &dir.0, &stop)
        .unwrap()
        .unwrap();
    assert!(image.height <= 16384 && image.width >= 640);
    assert_eq!(&image.pixels[..4], &[255; 4]);
    let print_size = (image.width, image.height);
    drop(image);
    let out = Fixture::new();
    let path = out.0.join("guide.png");
    assert!(
        generate(Destination::Png(path.clone()), &doc, &dir.0, &stop)
            .unwrap()
            .is_none()
    );
    let decoded = crate::capture_history::originals::decode_png(&fs::read(path).unwrap()).unwrap();
    assert_eq!((decoded.width, decoded.height), print_size);
    assert_eq!(&decoded.pixels[..4], &[17, 12, 9, 255]);
    let center = decoded.width as usize * 2;
    let mut bands = Vec::new();
    for row in decoded.pixels.chunks_exact(decoded.width as usize * 4) {
        if let Some(idx) = colors
            .iter()
            .position(|color| row[center..center + 4] == *color)
        {
            if bands.last() != Some(&idx) {
                bands.push(idx);
            }
        }
    }
    assert_eq!(bands, (0..64).map(|i| i % 2).collect::<Vec<_>>());
}

#[test]
fn sop_multi_asset_failure_leaves_no_debris_and_allows_safe_retry() {
    let src = Fixture::new();
    let out = Fixture::new();
    let stop = AtomicBool::new(false);
    let mut doc = draft();
    doc.push(
        "Second",
        "Note",
        "missing.png",
        (96, 64),
        (12, 8),
        None,
        StepCropMode::Focus,
    )
    .unwrap();
    src.frame("step.png", 96, 64, [20, 30, 40, 255]);
    for step in &mut doc.steps {
        step.serial = Some(97);
    }
    let html = out.0.join("guide.html");
    fs::write(&html, b"existing").unwrap();
    let markdown = || generate(Destination::Markdown(out.0.clone()), &doc, &src.0, &stop);
    let single = || generate(Destination::Html(html.clone()), &doc, &src.0, &stop);
    assert!(markdown().is_err());
    assert!(single().is_err());
    assert_eq!(fs::read_dir(&out.0).unwrap().count(), 1);
    assert_eq!(fs::read(&html).unwrap(), b"existing");
    src.frame("missing.png", 96, 64, [100, 60, 80, 255]);
    // A name collision after preparation must roll back already-renamed assets only.
    let race = Fixture::new();
    let pending = files::markdown(&race.0, &doc, &src.0, &stop).unwrap();
    let other = race.0.join("guide.md");
    fs::write(&other, b"other writer").unwrap();
    assert!(pending.commit(&stop).is_err());
    assert_eq!(fs::read(other).unwrap(), b"other writer");
    assert_eq!(fs::read_dir(&race.0).unwrap().count(), 1);
    assert!(markdown().unwrap().is_none());
    assert!(single().unwrap().is_none());
    assert_eq!(
        fs::read_to_string(&html)
            .unwrap()
            .matches("data:image/png;base64,")
            .count(),
        2
    );
    let md = out.0.join("guide.md");
    assert_eq!(
        fs::read_to_string(&html)
            .unwrap()
            .matches("class=\"num\">97</span>")
            .count(),
        2
    );
    let text = fs::read_to_string(&md).unwrap();
    assert_eq!(text.matches("## 97. ").count(), 2);
    for i in [1, 2] {
        assert!(text.contains(&format!("![Step 97](./assets/step-{i:02}.png)")));
    }
    assert_eq!(
        fs::read_to_string(&md)
            .unwrap()
            .matches("./assets/step-")
            .count(),
        2
    );
    let asset = out.0.join("assets/step-02.png");
    assert!(asset.is_file());
    fs::write(&asset, b"user changed asset").unwrap();
    assert!(markdown().is_err());
    fs::remove_file(md).unwrap();
    assert!(markdown().is_err());
    assert_eq!(fs::read(asset).unwrap(), b"user changed asset");
}

#[test]
fn sop_cancel_between_write_and_publish_preserves_existing_file() {
    let out = Fixture::new();
    let dest = out.0.join("guide.png");
    fs::write(&dest, b"original").unwrap();
    let stop = AtomicBool::new(false);
    let err = files::write(&dest, &stop, |file| {
        file.write_all(b"partial")?;
        stop.store(true, Ordering::Release);
        Ok(())
    })
    .and_then(|file| file.commit(&stop))
    .unwrap_err();
    assert_eq!(err.code(), HRESULT::from_win32(ERROR_CANCELLED.0));
    assert_eq!(fs::read(dest).unwrap(), b"original");
    assert_eq!(fs::read_dir(out.0.clone()).unwrap().count(), 1);
}

#[test]
fn sop_manual_mask_is_opaque_and_rejects_invalid_area_or_path_without_mutation() {
    let dir = Fixture::new();
    let stop = AtomicBool::new(false);
    let mut doc = draft();
    let step = &mut doc.steps[0];
    let color = [71, 67, 50, 255];
    dir.frame("step.png", 96, 64, color);
    let original = fs::read(dir.0.join("step.png")).unwrap();
    let area = SopRect {
        x: 86,
        y: 59,
        width: 10,
        height: 5,
    };
    for name in ["../step.png", "step.png:stream.png", ".\\step.png"] {
        let mut invalid = step.clone();
        invalid.frame_ref = name.into();
        assert!(invalid.add_mask(area));
        assert!(render(&dir.0, &invalid, 1, None, &stop).is_none(), "{name}");
    }
    assert!(!step.add_mask(SopRect { width: 11, ..area }));
    assert!(step.masks.is_empty());
    assert_eq!(fs::read(dir.0.join("step.png")).unwrap(), original);
    let unmasked = render(&dir.0, step, 1, None, &stop).unwrap();
    assert!(step.add_mask(area));
    assert!(!step.add_mask(area));
    let out = Fixture::new();
    generate(Destination::Markdown(out.0.clone()), &doc, &dir.0, &stop).unwrap();
    assert_eq!(fs::read(dir.0.join("step.png")).unwrap(), original);
    let image = crate::capture_history::originals::decode_png(
        &fs::read(out.0.join("assets/step-01.png")).unwrap(),
    )
    .unwrap();
    for (i, px) in image.pixels.chunks_exact(4).enumerate() {
        let inside = i % 96 >= 86 && i / 96 >= 59;
        assert_eq!(
            px,
            if inside {
                &[17, 12, 9, 255][..]
            } else {
                &unmasked.pixels[i * 4..i * 4 + 4]
            },
            "pixel {i}"
        );
    }
}

#[test]
fn sop_ocr_produces_reversible_source_masks_without_rewriting_the_capture() {
    let dir = Fixture::new();
    let path = dir.0.join("step.png");
    dir.frame("step.png", 96, 64, [44, 51, 89, 255]);
    let mut doc = draft();
    let step = &mut doc.steps[0];
    let stop = AtomicBool::new(false);
    let run = |step: &mut SopStep, text: &str| {
        let ocr = OcrDocument {
            source_width: 96,
            source_height: 64,
            full_text: text.into(),
            lines: vec![LineBox {
                text: text.into(),
                left: 8.5,
                top: 5.2,
                width: 30.,
                height: 12.,
                words: vec![],
            }],
        };
        detected_masks(step.frame_size, &ocr, &stop)
    };
    assert!(run(step, "ordinary").unwrap().is_empty());
    step.title = "test@example.com".into();
    let before = step.clone();
    let old = fs::read(&path).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&path)
        .unwrap();
    let masks = run(step, "test@example.com").unwrap();
    assert_eq!(
        masks,
        vec![SopRect {
            x: 6,
            y: 3,
            width: 35,
            height: 17
        }]
    );
    assert_eq!(*step, before);
    assert_eq!(fs::read(&path).unwrap(), old);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    drop(lock);
    step.masks = masks;
    let image = render(&dir.0, step, 1, None, &stop).unwrap();
    let i = (5 * 96 + 8) * 4;
    assert_eq!(&image.pixels[i..i + 4], &[17, 12, 9, 255]);
    step.masks.clear();
    let clear = render(&dir.0, step, 1, None, &stop).unwrap();
    assert_eq!(&clear.pixels[i..i + 4], &[44, 51, 89, 255]);
    assert_eq!(fs::read(&path).unwrap(), old);
}
