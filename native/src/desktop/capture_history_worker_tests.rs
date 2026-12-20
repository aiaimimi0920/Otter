//! Bounded background slots, exit draining, late loads, and corrupt-file protection; no foreground or real-profile operations.
use super::*;
use crate::capture_history::store::fixture::Root;

fn shot(pixel: u8) -> history::Screenshot {
    let image = crate::image_decode::Image {
        width: 1,
        height: 1,
        pixels: vec![pixel, 0, 0, 255].into(),
    };
    history::image::capture("same-unit".into(), &image, u64::from(pixel)).unwrap()
}

#[test]
fn older_save_receipt_cannot_clear_replacement_or_other_new_pending_originals() {
    let fixture = Root::new();
    let view: Shared = Default::default();
    let mut owner = Owner::new(view.clone(), Arc::new(|| {}));
    owner.install(Some(fixture.path().to_path_buf()));
    owner.shutdown();
    view.borrow_mut().screenshot(shot(10));
    owner.poll(); // Freeze revision N, regardless of how quickly its worker finishes.
    let mut other = shot(30);
    other.id = "different-unit".into();
    view.borrow_mut().screenshot(shot(20));
    view.borrow_mut().screenshot(other);
    owner.settle();
    assert!(view
        .borrow()
        .data
        .screenshots
        .iter()
        .all(|shot| shot.pending_original.is_some()));
    owner.shutdown();
    assert!(view
        .borrow()
        .data
        .screenshots
        .iter()
        .all(|shot| shot.pending_original.is_none()));
    drop(owner);
    let _com = crate::desktop::Apartment::new().unwrap();
    let (_, stored) = Store::open(fixture.path()).unwrap();
    assert_eq!(stored.screenshots.len(), 2);
    for (entry, expected) in stored.screenshots.iter().zip([30, 20]) {
        let raw = history::originals::raw_png(
            Some(fixture.path()),
            entry.original_digest.as_deref(),
            None,
        )
        .unwrap();
        assert_eq!(
            history::originals::decode_png(&raw).unwrap().pixels[0],
            expected
        );
    }
}

#[test]
fn late_startup_load_keeps_newer_original_for_same_unit() {
    let fixture = Root::new();
    let _com = crate::desktop::Apartment::new().unwrap();
    let (mut store, mut data) = Store::open(fixture.path()).unwrap();
    data.screenshot(shot(10));
    store.save(&data).unwrap();
    let old = data.screenshots[0].original_digest.clone().unwrap();
    drop(store);
    let view: Shared = Default::default();
    let mut owner = Owner::new(view.clone(), Arc::new(|| {}));
    owner.install(Some(fixture.path().to_path_buf()));
    view.borrow_mut().screenshot(shot(40));
    owner.shutdown();
    assert!(view.borrow().status.is_none());
    drop(owner);
    let (_, stored) = Store::open(fixture.path()).unwrap();
    assert_eq!(stored.screenshots.len(), 1);
    let latest = stored.screenshots[0].original_digest.as_deref();
    let raw = history::originals::raw_png(Some(fixture.path()), latest, None).unwrap();
    assert_eq!(history::originals::decode_png(&raw).unwrap().pixels[0], 40);
    assert!(history::originals::raw_png(Some(fixture.path()), Some(&old), None).is_none());
}
#[test]
fn shutdown_drains_capture_then_latest_color_save_and_reopens_both_lists() {
    let fixture = Root::new();
    let root = fixture.path();
    let view: Shared = Default::default();
    let mut owner = Owner::new(view.clone(), std::sync::Arc::new(|| {}));
    owner.install(Some(root.to_path_buf()));
    view.borrow_mut()
        .color(crate::stroke_style::Color(10, 20, 30));
    view.borrow_mut().capture(
        "capture".into(),
        crate::image_decode::Image {
            width: 2,
            height: 1,
            pixels: vec![0, 0, 255, 255, 0, 255, 0, 255].into(),
        },
    );
    owner.shutdown();
    assert!(owner.job.is_none());
    assert!(view.borrow().status.is_none());
    drop(owner);
    let _com = crate::desktop::Apartment::new().unwrap();
    let (_, data) = Store::open(root).unwrap();
    assert_eq!(data.colors[0].hex, "#0a141e");
    assert_eq!(data.screenshots[0].id, "capture");
}
#[test]
fn bad_load_keeps_session_history_usable_but_never_overwrites_source() {
    let fixture = Root::new();
    let root = fixture.path();
    std::fs::write(root.join("history.json"), b"broken").unwrap();
    let view: Shared = Default::default();
    let mut owner = Owner::new(view.clone(), std::sync::Arc::new(|| {}));
    owner.install(Some(root.to_path_buf()));
    view.borrow_mut().color(crate::stroke_style::Color(1, 2, 3));
    owner.shutdown();
    assert!(owner.failed);
    assert_eq!(view.borrow().data.colors.len(), 1);
    assert_eq!(std::fs::read(root.join("history.json")).unwrap(), b"broken");
}
#[test]
fn capture_queue_is_bounded_and_ordinary_images_do_not_enter_history() {
    let _com = crate::desktop::Apartment::new().unwrap();
    let state = crate::desktop::State::new(
        Some(crate::image_decode::Image {
            width: 1,
            height: 1,
            pixels: vec![0; 4].into(),
        }),
        false,
    )
    .unwrap();
    crate::desktop::capture_history_ui::record(&state);
    assert!(state.capture_history.borrow().captures.is_empty());
    for index in 0..8 {
        state.capture_history.borrow_mut().capture(
            index.to_string(),
            state.canvas.borrow().image.clone().unwrap(),
        );
    }
    assert_eq!(state.capture_history.borrow().captures.len(), 4);
    assert!(state.capture_history.borrow().status.is_some());
}

fn render_text_image(text: &str, width: u32, height: u32) -> crate::image_decode::Image {
    use windows::{
        core::w,
        Win32::{
            Foundation::{COLORREF, RECT},
            Graphics::Gdi::*,
        },
    };
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width as i32;
        info.bmiHeader.biHeight = -(height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB.0;
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old_bmp = SelectObject(dc, HGDIOBJ(dib.0));
        let bg = CreateSolidBrush(COLORREF(0x00ff_ffff));
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        FillRect(dc, &rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        let font = CreateFontW(
            44,
            0,
            0,
            0,
            FW_BOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        );
        let old_font = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x0010_1010));
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut wide,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        let _ = GdiFlush();
        let len = (width * height * 4) as usize;
        let mut pixels = std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec();
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
        SelectObject(dc, old_font);
        let _ = DeleteObject(HGDIOBJ(font.0));
        SelectObject(dc, old_bmp);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(dc);
        crate::image_decode::Image {
            width,
            height,
            pixels: pixels.into(),
        }
    }
}

#[test]
fn background_ocr_worker_indexes_real_text_once_and_does_not_loop_on_blank_images() {
    use otter_core::library_search_filter::Query;
    let fixture = Root::new();
    let root = fixture.path();
    let view: Shared = Default::default();
    let mut owner = Owner::new(view.clone(), Arc::new(|| {}));
    owner.install(Some(root.to_path_buf()));
    owner.shutdown();

    let text_img = render_text_image("OTTER 2026", 420, 120);
    let blank_img = crate::image_decode::Image {
        width: 32,
        height: 32,
        pixels: [255, 255, 255, 255].repeat(32 * 32).into(),
    };
    view.borrow_mut().capture("blank".into(), blank_img);
    view.borrow_mut().capture("ocr-doc".into(), text_img);

    // Pump background slot (captures -> saves -> OCR indexing -> OCR save) to quiescence.
    for _ in 0..16 {
        if owner.job.is_some() {
            owner.settle();
        }
        owner.poll();
        if owner.job.is_none() {
            break;
        }
    }
    assert!(
        owner.job.is_none(),
        "worker must settle cleanly without looping on empty images"
    );
    owner.poll();
    assert!(
        owner.job.is_none(),
        "second idle poll must not re-index already tried screenshots"
    );

    let has_pack = !otter_media::native_ocr::available_languages().is_empty();
    owner.shutdown();
    drop(owner);
    let _com = crate::desktop::Apartment::new().unwrap();
    let (_, restored) = Store::open(root).unwrap();
    assert_eq!(restored.screenshots.len(), 2);
    if has_pack {
        let ocr = restored.screenshots[0]
            .ocr_text
            .as_deref()
            .unwrap_or_default()
            .to_ascii_uppercase();
        assert!(
            ocr.contains("OTTER") && ocr.contains("2026"),
            "persisted history OCR text missing expected words: {ocr:?}"
        );
        let (mut colors, mut shots) = (Vec::new(), Vec::new());
        restored.filter(&Query::new("otter 2026"), &mut colors, &mut shots);
        assert_eq!(shots, vec![0]);
    }
}

#[test]
fn clear_invalidates_late_load_queued_and_in_flight_captures() {
    let _com = crate::desktop::Apartment::new().unwrap();
    let fixture = Root::new();
    let (mut store, mut old) = Store::open(fixture.path()).unwrap();
    old.screenshot(shot(5));
    store.save(&old).unwrap();
    drop(store);
    let view: Shared = Default::default();
    let mut owner = Owner::new(view.clone(), Arc::new(|| {}));
    owner.install(Some(fixture.path().to_owned()));
    view.borrow_mut().clear_screenshots();
    owner.shutdown();
    assert!(view.borrow().data.screenshots.is_empty());
    for id in ["active", "queued"] {
        view.borrow_mut().capture(
            id.into(),
            crate::image_decode::Image {
                width: 1,
                height: 1,
                pixels: vec![1, 2, 3, 255].into(),
            },
        );
    }
    owner.poll();
    assert!(view.borrow().encoding.is_some());
    view.borrow_mut().clear_screenshots();
    owner.shutdown();
    assert!(view.borrow().data.screenshots.is_empty());
    drop(owner);
    assert!(Store::open(fixture.path())
        .unwrap()
        .1
        .screenshots
        .is_empty());
}

#[test]
fn stale_ocr_and_vectors_do_not_touch_reused_unit_or_disable_saves() {
    let view: Shared = Default::default();
    let mut owner = Owner::new(view.clone(), Arc::new(|| {}));
    let first = shot(12);
    let old = first.key.clone();
    {
        let mut v = view.borrow_mut();
        v.screenshot(first);
        v.screenshot(shot(23));
        let revision = v.revision;
        v.apply_ocr(&old, "stale".into());
        v.apply_vectors(&old, Some("0".repeat(64)), None, Some("old".into()));
        assert_eq!(v.revision, revision);
        let new = &v.data.screenshots[0];
        assert!(new.ocr_text.is_none() && new.vector_digest.is_none());
        let key = new.key.clone();
        v.apply_ocr(&key, "current".into());
        assert_eq!(v.data.screenshots[0].ocr_text.as_deref(), Some("current"));
    }
    owner.optional_job = true;
    owner.job = Some(spawn_typed("otter-history-test", || Output::Failed).unwrap());
    owner.settle();
    assert!(!owner.failed && !owner.optional_job);
}
