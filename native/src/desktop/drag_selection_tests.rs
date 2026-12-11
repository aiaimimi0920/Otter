//! Actual selected hosts admit all ordered snapshots or none, without entering OLE.
use super::*;
use crate::desktop::{
    application::chrome::{selected_hosts, tests::with_selected_pins},
    document_window::DocumentWindow,
    workspace_window_fixture::with_private_input_desktop,
};

fn assert_no_preparation(docs: &[DocumentWindow], root: &std::path::Path, case: &str) {
    for doc in docs {
        assert!(doc.state.drag.pending.borrow().is_none(), "{case}: single");
        assert!(
            doc.state.drag.pending_batch.borrow().is_none(),
            "{case}: batch"
        );
    }
    assert!(!root.exists(), "{case}: preparation created disk output");
}

#[test]
fn unavailable_selected_pin_rejects_the_whole_group_without_single_fallback() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        for count in [2, 3] {
            for case in [
                "locked", "dialog", "editing", "animated", "live", "not-pin", "empty",
            ] {
                let order: Vec<_> = (0..count).collect();
                with_selected_pins(&order, |docs| {
                    let fixture = Fixture::new();
                    let source = &docs[0];
                    let target = &docs[1].state;
                    let selected = selected_hosts(&source.state.chrome, source.window.0).unwrap();
                    let stamps: Vec<_> = docs
                        .iter()
                        .map(|doc| doc.state.canvas.borrow().editor.document_stamp())
                        .collect();
                    match case {
                        "locked" => target.group_locked.set(true),
                        "dialog" => target.file_dialog.set(true),
                        "editing" => target.canvas.borrow_mut().display_waiting = true,
                        "animated" => target.anim_active.set(true),
                        "live" => target.live_pin.set(true),
                        "not-pin" => target.canvas.borrow_mut().pinned = false,
                        "empty" => target.canvas.borrow_mut().image = None,
                        _ => unreachable!(),
                    }
                    assert!(
                        start(source.window.0, &source.state, Ok(fixture.root.clone())).is_err(),
                        "count={count}, case={case}"
                    );
                    assert_no_preparation(docs, &fixture.root, case);
                    assert_eq!(
                        selected_hosts(&source.state.chrome, source.window.0).unwrap(),
                        selected,
                        "{case}: selection changed"
                    );
                    for (doc, stamp) in docs.iter().zip(stamps) {
                        assert!(stamp.matches(&doc.state.canvas.borrow().editor), "{case}");
                    }
                    target.file_dialog.set(false);
                });
            }
        }
    });
}

#[test]
fn borrowed_or_stale_selected_host_never_becomes_a_smaller_drag() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        for case in ["canvas-borrow", "frame-borrow", "closed"] {
            with_selected_pins(&[0, 1, 2], |docs| {
                let fixture = Fixture::new();
                let source = &docs[0];
                let target = &docs[1];
                let canvas = (case == "canvas-borrow").then(|| target.state.canvas.borrow_mut());
                let frame =
                    (case == "frame-borrow").then(|| target.state.resolved_display.borrow_mut());
                if case == "closed" {
                    DestroyWindow(target.window.0).unwrap();
                    assert!(
                        selected_hosts(&source.state.chrome, source.window.0).is_err(),
                        "stale selection cannot be filtered into a subset"
                    );
                }
                assert!(
                    start(source.window.0, &source.state, Ok(fixture.root.clone())).is_err(),
                    "{case}"
                );
                assert_no_preparation(docs, &fixture.root, case);
                drop((canvas, frame));
            });
        }
    });
}

#[test]
fn oversized_selection_is_rejected_before_any_worker_or_cache_is_created() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let order: Vec<_> = (0..crate::desktop::open_job::MAX_BATCH + 1).collect();
        with_selected_pins(&order, |docs| {
            let fixture = Fixture::new();
            let source = &docs[0];
            assert_eq!(
                selected_hosts(&source.state.chrome, source.window.0)
                    .unwrap()
                    .len(),
                order.len()
            );
            assert_eq!(
                start(source.window.0, &source.state, Ok(fixture.root.clone())).unwrap_err(),
                "Too many selected pins for native batch drag"
            );
            assert_no_preparation(docs, &fixture.root, "oversized");
        });
    });
}

#[test]
fn every_selected_pin_can_start_the_complete_ordered_png_batch() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        for (count, origin) in [(3, 0), (3, 1), (3, 2), (32, 16)] {
            let order: Vec<_> = (0..count).rev().collect();
            with_selected_pins(&order, |docs| {
                let fixture = Fixture::new();
                let source = &docs[origin];
                let expected: Vec<_> = order
                    .iter()
                    .map(|&index| {
                        let doc = &docs[index];
                        (doc.window.0, (&*doc.state as *const State) as isize)
                    })
                    .collect();
                assert_eq!(
                    selected_hosts(&source.state.chrome, source.window.0).unwrap(),
                    expected
                );
                start(source.window.0, &source.state, Ok(fixture.root.clone())).unwrap();
                assert!(source.state.drag.pending.borrow().is_none());
                let mut pending = source.state.drag.pending_batch.borrow_mut().take().unwrap();
                KillTimer(Some(source.window.0), TIMER).unwrap();
                assert_eq!(
                    pending
                        .stamps
                        .iter()
                        .map(|(h, m, _)| (*h, *m))
                        .collect::<Vec<_>>(),
                    expected
                );
                let deadline = Instant::now() + Duration::from_secs(15);
                let ready = loop {
                    if let Some(output) = pending.job.take_ready() {
                        break output.unwrap().unwrap();
                    }
                    assert!(Instant::now() < deadline, "batch worker did not finish");
                    std::thread::sleep(Duration::from_millis(1));
                };
                let (paths, _, lock) = ready.publish(&AtomicBool::new(false)).unwrap();
                assert_eq!(paths.len(), order.len());
                for (&index, path) in order.iter().zip(&paths) {
                    assert_eq!(
                        path.file_name().unwrap().to_string_lossy(),
                        format!("selected-{index}.png")
                    );
                    let image = crate::desktop::export::decode_png(fs::read(path).unwrap());
                    assert_eq!((image.width, image.height), (2, 2));
                    assert_eq!(
                        image.pixels.as_ref(),
                        [index as u8 + 1, 80, 120, 255].repeat(4),
                        "selected pin {index}"
                    );
                }
                assert_eq!(
                    selected_hosts(&source.state.chrome, source.window.0).unwrap(),
                    expected
                );
                drop(lock);
            });
        }
    });
}
