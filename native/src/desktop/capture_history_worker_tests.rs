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
