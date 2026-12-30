//! Lossless full-resolution pin restoration, original-coordinate monitor clamping,
//! disk pruning, legacy fallback, and full-res drag-out tests for CaptureHistory.
use super::*;
use crate::capture_history::{originals, store::fixture::Root, store::Store};
use crate::desktop::capture_history_ui::{Action, Shared};
use std::sync::atomic::AtomicBool;

fn pattern_image(width: u32, height: u32) -> crate::image_decode::Image {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let a = if (20..40).contains(&x) && (20..40).contains(&y) {
                0
            } else if (x ^ y) % 7 == 0 {
                140
            } else {
                255
            };
            let b = ((u32::from((x * 13) as u8) * u32::from(a) + 127) / 255) as u8;
            let g = ((u32::from((y * 17) as u8) * u32::from(a) + 127) / 255) as u8;
            let r = ((u32::from(((x + y) * 29) as u8) * u32::from(a) + 127) / 255) as u8;
            pixels.extend_from_slice(&[b, g, r, a]);
        }
    }
    crate::image_decode::Image {
        width,
        height,
        pixels: pixels.into(),
    }
}

#[test]
fn recycled_pins_fit_dpi_work_areas_and_stagger_collisions() {
    let areas = [([-1920, 0, 0, 1040], 96), ([0, 0, 3840, 2088], 144)];
    for (case, raw, size, expected) in [
        ("taskbar portrait", [3820, 2130], (345, 509), [3483, 1567]),
        ("oversize height", [3820, 2130], (345, 2400), [3483, 12]),
        ("oversize width", [200, 400], (4200, 300), [12, 400]),
        ("full width", [0, 400], (3840, 600), [0, 400]),
        ("negative monitor", [-200, 80], (345, 509), [-353, 80]),
        ("saved position", [40, 100], (100, 100), [40, 100]),
    ] {
        assert_eq!(
            restore::recycle_origin(raw, size, &areas, &[]),
            expected,
            "{case}"
        );
    }
    assert_eq!(
        restore::recycle_origin([3820, 2130], (345, 509), &areas, &[[3483, 1567]]),
        [3453, 1537]
    );
    assert_eq!(
        restore::clamp_origin_to_monitors([3200, 1600], (345, 509), &[areas[1].0]),
        [3200, 1579]
    );
}

#[test]
fn clamp_origin_preserves_inbounds_and_cross_monitor_and_clamps_offscreen() {
    let single = [[0, 0, 1920, 1080]];
    assert_eq!(
        restore::clamp_origin_to_monitors([120, 80], (400, 300), &single),
        [120, 80]
    );
    let dual = [[0, 0, 1920, 1080], [1920, 0, 3840, 1080]];
    assert_eq!(
        restore::clamp_origin_to_monitors([1800, 100], (300, 200), &dual),
        [1800, 100],
        "pin spanning two active monitors keeps exact original coordinates"
    );
    assert_eq!(
        restore::clamp_origin_to_monitors([-1500, 140], (400, 300), &single),
        [0, 140],
        "unplugged left monitor clamps pin into remaining monitor"
    );
    assert_eq!(
        restore::clamp_origin_to_monitors([1750, 920], (400, 300), &single),
        [1520, 780]
    );
    assert_eq!(
        restore::clamp_origin_to_monitors([100, 300], (800, 2400), &single),
        [100, 0],
        "tall scrolling capture aligns top edge without clamp panic"
    );
    for (raw, expected) in [
        ([i32::MIN, i32::MIN], [0, 0]),
        ([i32::MAX, i32::MAX], [1520, 780]),
    ] {
        let placed = restore::placement(raw, (400, 300), &single, &[]);
        assert_eq!(placed, expected);
        assert_ne!(
            placed,
            restore::placement(raw, (400, 300), &single, &[placed])
        );
    }
    assert_eq!(
        restore::placement([i32::MAX; 2], (1920, 1080), &single, &[[0, 0]]),
        [0, 0],
        "no legal distinct placement for a full-monitor pin"
    );
}

#[test]
fn disk_store_persists_lossless_original_prunes_deleted_and_falls_back_on_legacy() {
    let fixture = Root::new();
    let root = fixture.path();
    let src = pattern_image(640, 360);
    let view: Shared = Default::default();
    let mut owner = worker::Owner::new(view.clone(), std::sync::Arc::new(|| {}));
    owner.install(Some(root.to_path_buf()));
    let region =
        crate::capture_last_region::Last::new([140, 95, 780, 455], vec![[0, 0, 1920, 1080]])
            .unwrap();
    view.borrow_mut()
        .capture_with_meta("hd-1".into(), src.clone(), Some([140, 95]), Some(&region));
    owner.shutdown();

    let digest = view.borrow().data.screenshots[0]
        .original_digest
        .clone()
        .unwrap();
    let file_path = originals::dir(root).join(format!("{digest}.png"));
    assert!(
        file_path.is_file(),
        "lossless original PNG must exist on disk"
    );
    assert!(
        view.borrow().data.screenshots[0].pending_original.is_none(),
        "flushed original must not stay resident in RAM"
    );
    drop(owner);

    let _com = crate::desktop::Apartment::new().unwrap();
    let (mut store, loaded) = Store::open(root).unwrap();
    let shot = &loaded.screenshots[0];
    assert_eq!(shot.capture_origin(), Some([140, 95]));
    let fallback = crate::capture_history::image::decode_preview(&shot.thumbnail)
        .unwrap()
        .image;
    assert_eq!((fallback.width, fallback.height), (240, 135));
    let load = || originals::load(Some(root), shot.original_digest.as_deref(), None, &fallback);
    let decoded = load();
    assert_eq!((decoded.width, decoded.height), (640, 360));
    assert_eq!(
        &*decoded.pixels, &*src.pixels,
        "1:1 lossless pixel round-trip"
    );

    // Simulate legacy entry without original file on disk -> smooth fallback to 240px preview.
    std::fs::remove_file(&file_path).unwrap();
    let legacy_loaded = load();
    assert_eq!((legacy_loaded.width, legacy_loaded.height), (240, 135));

    // Write again, then remove from Data and save -> prune cleans up disk PNG.
    let png = originals::encode_png(&src).unwrap();
    originals::write(root, &digest, &png).unwrap();
    assert!(file_path.is_file());
    let mut empty = loaded.clone();
    assert!(empty.remove("hd-1"));
    store.save(&empty).unwrap();
    assert!(
        !file_path.exists(),
        "deleted history entry must prune disk original"
    );
}

#[test]
fn application_restores_1_to_1_size_at_clamped_capture_origin_and_drags_full_res_png() {
    unsafe {
        let serial = crate::loom_bridge_client::tests::execution_job::SERIAL
            .lock()
            .unwrap();
        let _com = crate::desktop::Apartment::new().unwrap();
        let instance = crate::desktop::workspace_window_fixture::register();
        let initial =
            DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(instance, initial);
        let fixture = Root::new();
        app.capture_history
            .install(Some(fixture.path().to_path_buf()));
        app.capture_history.shutdown();

        let src = pattern_image(520, 310);
        let mut captured =
            crate::desktop::open_image::PreparedDocument::from_image(src.clone(), true).unwrap();
        captured.record_history = true;
        captured.capture_origin = Some(POINT { x: -90000, y: 60 });
        let meta = crate::capture_job::Context::region(captured.capture_origin, 520, 310, "gdi")
            .metadata(false, false);
        captured.capture_source =
            Some(crate::desktop::canvas::CaptureSource::from_session(&meta.to_string()).unwrap());
        app.add_prepared(vec![captured], false).unwrap();
        app.capture_history.shutdown();

        let origin = crate::desktop::capture_history_ui::origin(&app.documents[0].state);
        let shot = app.capture_history.view.borrow().data.screenshots[0].clone();
        let thumb = crate::capture_history::image::decode_preview(&shot.thumbnail)
            .unwrap()
            .image;
        assert_eq!((thumb.width, thumb.height), (240, 143));

        app.apply_history(&origin, Action::Reuse(shot.key.clone(), thumb.clone()))
            .unwrap();
        let source = &app.documents[0];
        crate::desktop::open_job::finish(source.window.0, &source.state, true);
        app.pending_windows(false).unwrap();
        let restored = app.documents.last().unwrap();
        assert!(restored.state.canvas.borrow().pinned);
        assert_eq!(app.capture_history.view.borrow().data.screenshots.len(), 1);
        let image = restored.state.canvas.borrow().image.clone().unwrap();
        assert_eq!((image.width, image.height), (520, 310));
        assert_eq!(&*image.pixels, &*src.pixels);

        let monitors = crate::desktop::capture_monitors::work_areas()
            .unwrap()
            .into_iter()
            .map(|(area, _)| area)
            .collect::<Vec<_>>();
        let expected_xy = restore::clamp_origin_to_monitors([-90000, 60], (520, 310), &monitors);
        let mut win_rc = RECT::default();
        GetWindowRect(restored.window.0, &mut win_rc).unwrap();
        assert_eq!([win_rc.left, win_rc.top], expected_xy);
        use windows::Win32::Graphics::Gdi::{
            CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion,
        };
        // The hidden fixture does not receive WM_PAINT, which normally applies the prepared mask.
        crate::desktop::hit_region::update(restored.window.0, &restored.state).unwrap();
        let region = CreateRectRgn(0, 0, 0, 0);
        let kind = GetWindowRgn(restored.window.0, region);
        let hits = (PtInRegion(region, 30, 30), PtInRegion(region, 10, 30));
        let _ = DeleteObject(region.into());
        assert_ne!(kind.0, 0);
        assert_eq!((hits.0.as_bool(), hits.1.as_bool()), (false, true));
        assert_eq!(
            (win_rc.right - win_rc.left, win_rc.bottom - win_rc.top),
            (520, 310)
        );

        // History drag-out stages full-resolution 520x310 PNG instead of 240x143 thumbnail.
        let drag_in = crate::desktop::drag_prepare::Input::from_history_original(
            thumb,
            Some(fixture.path().to_path_buf()),
            shot.original_digest.clone(),
            None,
            fixture.path().to_path_buf(),
            "history_1_520x310".into(),
            Default::default(),
        );
        let mut job = crate::desktop::drag_batch_prepare::Job::start(vec![drag_in]).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !job.is_finished() {
            assert!(
                std::time::Instant::now() < deadline,
                "history drag timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let ready = job.take_ready().unwrap().unwrap().unwrap();
        let (paths, _preview, _lock, _handles) =
            ready.commit_with_handles(&AtomicBool::new(false)).unwrap();
        let dragged = originals::decode_png(&std::fs::read(&paths[0]).unwrap()).unwrap();
        assert_eq!((dragged.width, dragged.height), (520, 310));
        assert!(dragged.pixels.as_ref() == src.pixels.as_ref());
        drop((_handles, _lock));
        let _ = std::fs::remove_dir_all(fixture.path().join("clipboard_cache"));

        app.shutdown();
        drop(serial);
    }
}

#[test]
fn application_persists_non_destructive_vectors_on_pin_close_restores_live_editor_and_prunes_on_clear(
) {
    use crate::{editor::Tool, text_annotation::TextAnnotation, viewport::Point};
    unsafe {
        let serial = crate::loom_bridge_client::tests::execution_job::SERIAL
            .lock()
            .unwrap();
        let _com = crate::desktop::Apartment::new().unwrap();
        let instance = crate::desktop::workspace_window_fixture::register();
        let initial =
            DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(instance, initial);
        let fixture = Root::new();
        let root = fixture.path().to_path_buf();
        app.capture_history.install(Some(root.clone()));
        app.capture_history.shutdown();

        let src = pattern_image(320, 180);
        let mut captured =
            crate::desktop::open_image::PreparedDocument::from_image(src.clone(), true).unwrap();
        captured.record_history = true;
        let meta =
            crate::capture_job::Context::region(None, 320, 180, "gdi").metadata(false, false);
        captured.capture_source =
            Some(crate::desktop::canvas::CaptureSource::from_session(&meta.to_string()).unwrap());
        app.add_prepared(vec![captured], false).unwrap();
        app.capture_history.poll(); // Close while the encoder owns the capture.

        // Annotate the live captured pin with arrow + text + serial badge + spotlight dim.
        let pin_doc = app.documents.last().unwrap();
        let pin_hwnd = pin_doc.window.0;
        {
            let mut canvas = pin_doc.state.canvas.borrow_mut();
            canvas
                .editor
                .begin(Tool::Arrow, Point { x: 20.0, y: 20.0 })
                .unwrap();
            canvas.editor.extend(Point { x: 140.0, y: 80.0 }).unwrap();
            assert!(canvas.editor.commit());
            let text = TextAnnotation::new("Editable Note", "Segoe UI", 18.0, false).unwrap();
            let size = crate::desktop::measure_annotation_text(&text).unwrap();
            canvas
                .editor
                .insert_text(Point { x: 30.0, y: 100.0 }, size, text)
                .unwrap();
            canvas
                .editor
                .insert_serial(Point { x: 200.0, y: 60.0 }, 16.0, "Segoe UI")
                .unwrap();
            canvas.editor.set_spotlight_percent(45).unwrap();
        }
        // Include a local correction in the same on-disk sidecar as the strokes.
        use crate::desktop::{
            local_ocr_inline, translation_blocks::Blocks, translation_overrides::Table,
        };
        let payload = serde_json::json!({"sourceWidth":320,"sourceHeight":180,"textBlocks":[
            {"left":22,"top":30,"width":75,"height":19,"text":"Before"},
            {"left":22,"top":55,"width":75,"height":19,"text":"Untouched"}]});
        let digest = local_ocr_inline::payload_digest(&payload).unwrap();
        let region = crate::crop_geometry::Rect {
            x: 0.,
            y: 0.,
            width: 320.,
            height: 180.,
        };
        let blocks = Blocks::read_local_ocr(&payload, &digest, 0, (320, 180), region).unwrap();
        let mut table = Table::default();
        assert!(table.change(&blocks.key, 0, Some("After".into())));
        table.toggle_mode(&blocks.key);
        assert!(table.bind_local(&blocks, [320, 180]));
        pin_doc
            .state
            .extension_document
            .borrow_mut()
            .translation_changed(table);
        crate::desktop::application::chrome::close_pin(pin_hwnd, &pin_doc.state);
        app.capture_history.shutdown();

        let shot = app.capture_history.view.borrow().data.screenshots[0].clone();
        let first_digest = shot
            .vector_digest
            .clone()
            .expect("closing annotated pin must persist vector digest");
        assert!(
            shot.pending_vectors.is_none(),
            "flushed vector bytes must not stay resident in RAM"
        );
        let first_vec_path = originals::dir(&root).join(format!("{first_digest}.vec.json"));
        assert!(
            first_vec_path.is_file(),
            "vector sidecar must exist on disk"
        );

        // Reopen from history and verify full editable vector editor + base layers + exact capture identity.
        let stored = std::fs::read(&first_vec_path).unwrap();
        assert!(!std::str::from_utf8(&stored).unwrap().contains("Untouched"));
        assert!(Table::from_history(&stored, [321, 180]).is_err());
        let origin = crate::desktop::capture_history_ui::origin(&app.documents[0].state);
        let thumb = crate::capture_history::image::decode_preview(&shot.thumbnail)
            .unwrap()
            .image;
        for corrupt_original in [true, false] {
            let mut damaged = shot.clone();
            if corrupt_original {
                damaged.pending_original = Some(vec![1].into());
            } else {
                damaged.vector_digest = Some(originals::digest(b"broken"));
                damaged.pending_vectors = Some(b"broken".to_vec().into());
            }
            let mut view = crate::desktop::capture_history_ui::View::default();
            view.profile_root = Some(root.clone());
            view.screenshot(damaged);
            let batch = restore::snapshot(
                app.documents[0].window.0,
                &view,
                vec![(shot.key.clone(), thumb.clone())],
            )
            .unwrap();
            assert!(batch.prepare(&AtomicBool::new(false)).is_err());
        }
        app.apply_history(&origin, Action::Reuse(shot.key.clone(), thumb.clone()))
            .unwrap();
        let source = &app.documents[0];
        crate::desktop::open_job::finish(source.window.0, &source.state, true);
        app.pending_windows(false).unwrap();
        let reopened = app.documents.last().unwrap();
        assert!(std::sync::Arc::ptr_eq(
            reopened.state.history_key.borrow().as_ref().unwrap(),
            &shot.key
        ));
        {
            let mut canvas = reopened.state.canvas.borrow_mut();
            let image = canvas
                .image
                .as_ref()
                .expect("restored pin must keep base image");
            assert_eq!((image.width, image.height), (320, 180));
            assert!(canvas.editor.layers().is_some());
            assert_eq!(canvas.editor.elements().len(), 3);
            assert_eq!(canvas.editor.elements()[0].tool, Tool::Arrow);
            assert_eq!(
                canvas.editor.elements()[1].text.as_ref().unwrap().content(),
                "Editable Note"
            );
            assert_eq!(canvas.editor.elements()[2].tool, Tool::Serial);
            assert_eq!(canvas.editor.spotlight_percent(), 45);
            let layer = canvas.translation.as_ref().unwrap();
            assert!(layer.current(&canvas, None) && layer.has_edits());
            assert_eq!(layer.render.0.blocks[0].text, "After");
            assert_eq!(
                layer.mode,
                crate::desktop::translation_overrides::Mode::FrostedOverlay
            );
            assert_eq!(layer.blocks.items.len(), 1);
            // Re-edit the restored pin and clear all annotations; closing must prune old sidecar.
            reopened
                .state
                .extension_document
                .borrow_mut()
                .translation_changed(Table::default());
            canvas.translation = None;
            assert!(canvas.editor.remove_many(&[0, 1, 2]).unwrap());
            canvas.editor.set_spotlight_percent(60).unwrap();
        }
        crate::desktop::application::chrome::close_pin(reopened.window.0, &reopened.state);
        app.capture_history.shutdown();

        assert!(
            app.capture_history.view.borrow().data.screenshots[0]
                .vector_digest
                .is_none(),
            "clearing all vectors must clear vector_digest"
        );
        assert!(
            !first_vec_path.exists(),
            "pruned vector sidecar must be removed from disk"
        );

        app.shutdown();
        drop(serial);
    }
}
