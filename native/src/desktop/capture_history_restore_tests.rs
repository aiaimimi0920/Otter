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

        let monitors = crate::desktop::capture_monitors::snapshot().unwrap();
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
