//! Stacked preview badge, multi-pin & history batch PNG staging, CF_HDROP order, and cancel cleanup tests.
use super::*;
use std::{
    fs,
    time::{Duration, Instant},
};
use windows::Win32::System::{
    Com::CoCreateGuid,
    Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    Ole::ReleaseStgMedium,
};

fn make_temp_root(tag: &str) -> PathBuf {
    let guid = unsafe { CoCreateGuid().unwrap() };
    let root = crate::test_temp_root().join(format!("otter-batch-drag-{tag}-{guid:?}"));
    fs::create_dir_all(&root).unwrap();
    root
}

fn solid_preview(w: u32, h: u32, bgra: [u8; 4]) -> drag_preview::Preview {
    drag_preview::Preview {
        width: w,
        height: h,
        pixels: bgra.repeat((w * h) as usize).into(),
    }
}

fn solid_image(w: u32, h: u32, bgra: [u8; 4]) -> crate::desktop::image::Image {
    crate::desktop::image::Image {
        width: w,
        height: h,
        pixels: bgra.repeat((w * h) as usize).into(),
    }
}

fn wait_ready(job: &mut Job) -> Output {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if let Some(output) = job.take_ready() {
            return output;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("batch drag job timed out");
}

#[test]
fn stacked_preview_preserves_single_and_renders_blue_badge_for_multi() {
    let p1 = solid_preview(80, 60, [0, 0, 255, 255]);
    let single = drag_stacked_preview::compose(std::slice::from_ref(&p1), 1).unwrap();
    assert_eq!((single.width, single.height), (80, 60));
    assert_eq!(single.pixels.as_ref(), p1.pixels.as_ref());

    let p2 = solid_preview(80, 60, [0, 200, 0, 255]);
    let p3 = solid_preview(80, 60, [220, 80, 0, 255]);
    let stacked = drag_stacked_preview::compose(&[p1, p2, p3], 3).unwrap();
    assert!(stacked.width > 0 && stacked.width <= drag_preview::MAX_EDGE);
    assert!(stacked.height > 0 && stacked.height <= drag_preview::MAX_EDGE);
    assert_eq!(
        stacked.pixels.len(),
        (stacked.width * stacked.height * 4) as usize
    );
    let has_blue_badge = stacked
        .pixels
        .chunks_exact(4)
        .any(|px| px[0] > 200 && px[1] > 70 && px[1] < 130 && px[2] < 70 && px[3] == 255);
    assert!(
        has_blue_badge,
        "stacked preview must render #2563EB count badge"
    );
}

#[test]
fn move_or_ole_error_cannot_publish_the_original_batch_paths() {
    use drag_transport::Outcome::*;
    let paths = [PathBuf::from("one.png"), PathBuf::from("two.png")];
    for (result, expected_calls) in [
        (Ok(Moved), 0),
        (Ok(Copied), 1),
        (Ok(Cancelled), 1),
        (Err(windows::Win32::Foundation::E_FAIL.into()), 0),
    ] {
        let expected_error = result.is_err();
        let mut calls = 0;
        let completed = complete_drag(result, &paths, |published| {
            assert_eq!(published, paths);
            calls += 1;
            Ok(())
        });
        assert_eq!(completed.is_err(), expected_error);
        assert_eq!(calls, expected_calls);
    }
}

#[test]
fn multi_pin_batch_stages_three_ordered_pngs_and_roundtrips_cf_hdrop() {
    unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let root = make_temp_root("pins");
        let colors = [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255]];
        let inputs: Vec<_> = colors
            .iter()
            .enumerate()
            .map(|(i, &bgra)| {
                let canvas =
                    crate::desktop::canvas::Canvas::new(Some(solid_image(16, 12, bgra))).unwrap();
                drag_prepare::Input::capture(
                    &canvas,
                    None,
                    root.clone(),
                    format!("pin_{}", i + 1),
                    Default::default(),
                )
                .unwrap()
            })
            .collect();
        let mut job = Job::start(inputs).unwrap();
        let ready = wait_ready(&mut job).unwrap().unwrap();
        assert!(ready.preview.width <= drag_preview::MAX_EDGE);
        let cancel = AtomicBool::new(false);
        let (paths, _preview, lock, handles) = ready.commit_with_handles(&cancel).unwrap();
        assert_eq!(paths.len(), 3);
        for (i, path) in paths.iter().enumerate() {
            let bytes = fs::read(path).unwrap();
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
            assert!(path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains(&format!("pin_{}", i + 1)));
            assert!(OpenOptions::new().write(true).open(path).is_err());
        }

        let payload = drag_transport::data::prepare(&paths).unwrap();
        let mut medium = payload
            .object
            .GetData(&drag_transport::data::format())
            .unwrap();
        let hglobal = medium.u.hGlobal;
        let size = GlobalSize(hglobal);
        let ptr = GlobalLock(hglobal);
        assert!(!ptr.is_null());
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), size);
        let parsed = crate::desktop::paste_input::file::parse(bytes).unwrap();
        let _ = GlobalUnlock(hglobal);
        ReleaseStgMedium(&mut medium);
        assert_eq!(parsed, paths);

        drop((handles, lock));
        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn history_batch_and_pre_commit_cancel_clean_up_staged_files() {
    let root = make_temp_root("history");
    let inputs: Vec<_> = (0..3)
        .map(|i| {
            drag_prepare::Input::from_image(
                solid_image(10, 10, [i as u8 * 60, 100, 200, 255]),
                root.clone(),
                format!("hist_{i}"),
                Default::default(),
            )
        })
        .collect();
    let mut job = Job::start(inputs).unwrap();
    let ready = wait_ready(&mut job).unwrap().unwrap();
    let cancel = AtomicBool::new(false);
    let (paths, _, lock, handles) = ready.commit_with_handles(&cancel).unwrap();
    assert_eq!(paths.len(), 3);
    assert!(paths.iter().all(|p| p.exists()));
    drop((handles, lock));

    let cancel_root = make_temp_root("cancel");
    let cancel_inputs: Vec<_> = (0..2)
        .map(|i| {
            drag_prepare::Input::from_image(
                solid_image(8, 8, [40, 40, 40, 255]),
                cancel_root.clone(),
                format!("drop_{i}"),
                Default::default(),
            )
        })
        .collect();
    let mut job = Job::start(cancel_inputs).unwrap();
    let ready = wait_ready(&mut job).unwrap().unwrap();
    let cancelled = AtomicBool::new(true);
    assert!(ready.commit_with_handles(&cancelled).is_err());
    let cache_dir = cancel_root.join("clipboard_cache");
    let pngs = fs::read_dir(&cache_dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "png"))
        .count();
    assert_eq!(
        pngs, 0,
        "cancelled batch must not leave staged or published PNGs"
    );
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&cancel_root);
}
