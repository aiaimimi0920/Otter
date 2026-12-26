//! Real review HWND, isolated desktop, bounded Shell packets and detached editor snapshots.
use super::*;
use crate::desktop::{
    application::Application, document_window::DocumentWindow, workspace_window_fixture, State,
};
use crate::viewport::Point;

#[test]
fn double_click_row_and_badge_edit_in_place_without_relocating_target() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let (_guard, hwnd, _) = fixture(1);
        settle(hwnd);
        let (row, edit, step) =
            read(|s| (s.layout.row(0, 0.), s.edits[3], s.step().unwrap().clone())).unwrap();
        for (index, n) in [47, 82].into_iter().enumerate() {
            let pos = if index == 0 {
                (row.left + 14., row.top + 18.)
            } else {
                let dst = read(|s| s.stage_image().unwrap()).unwrap();
                let b = otter_core::sop_document::badge_bounds(
                    step.frame_size,
                    step.click_pt,
                    step.control_box,
                )
                .unwrap();
                (
                    dst.left
                        + (b.x + b.width / 2) as f32 * (dst.right - dst.left)
                            / step.frame_size.0 as f32,
                    dst.top
                        + (b.y + b.height / 2) as f32 * (dst.bottom - dst.top)
                            / step.frame_size.1 as f32,
                )
            };
            for m in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
                press(hwnd, m, pos);
            }
            assert_eq!(GetFocus(), edit);
            let mut rc = RECT::default();
            GetWindowRect(edit, &mut rc).unwrap();
            let scale = read(|s| s.layout.dpi / 96.).unwrap();
            let mut p = POINT {
                x: (pos.0 * scale) as i32,
                y: (pos.1 * scale) as i32,
            };
            assert!(ClientToScreen(hwnd, &mut p).as_bool());
            assert!(p.x >= rc.left && p.x < rc.right && p.y >= rc.top && p.y < rc.bottom);
            SetWindowTextW(edit, &HSTRING::from(n.to_string())).unwrap();
            let _ = SetFocus(Some(hwnd));
            settle(hwnd);
            check_fields(hwnd);
            let st = read(|s| s.step().unwrap().clone()).unwrap();
            assert_eq!(
                (st.number(0), st.click_pt, st.control_box),
                (n, step.click_pt, step.control_box)
            );
        }
    });
}

#[test]
fn shell_drop_is_atomic_undoable_and_does_not_invent_a_click() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let (_guard, hwnd, dir) = fixture(1);
        settle(hwnd);
        let path = dir.join("step-0.png");
        let send = |names: &[&str]| {
            crate::desktop::file_drop::tests::send_packet(hwnd, names);
            settle(hwnd);
        };
        let file = path.to_str().unwrap();
        send(&[file, dir.join("missing.png").to_str().unwrap()]);
        assert_eq!(
            read(|s| (s.doc.steps.len(), s.status)),
            Some((1, Some("sop-review-import-failed")))
        );
        send(&[file, file]);
        read(|s| {
            assert_eq!((s.doc.steps.len(), s.selected), (3, 1));
            let step = s.step().unwrap();
            assert!(!step.marked);
            assert_ne!(step.frame_ref, "step-0.png");
            assert_eq!(
                &s.preview.current().unwrap().pixels[..],
                &export::load_step(&dir, step).unwrap().pixels[..]
            );
        })
        .unwrap();
        button(hwnd, Action::Undo);
        assert_eq!(read(|s| s.doc.steps.len()), Some(1));
        button(hwnd, Action::Redo);
        settle(hwnd);
        assert_eq!(
            read(|s| s.preview.current().is_some() && s.doc.steps.len() == 3),
            Some(true)
        );
    });
}

unsafe fn open_link(app: &mut Application, hwnd: HWND) {
    button(hwnd, Action::DeepEdit);
    let until = Instant::now() + Duration::from_secs(12);
    while read(|s| s.timer) == Some(true) {
        assert!(Instant::now() < until);
        jobs::tick(hwnd);
        transfer::open_pending(app, false);
        std::thread::yield_now();
    }
    assert_eq!(read(|s| s.status), Some(Some("sop-review-link-ready")));
}

#[test]
fn masked_step_keeps_its_last_safe_version_across_crop_and_flip() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let inst = workspace_window_fixture::register();
        let host = DocumentWindow::create(inst, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(inst, host);
        let (_guard, hwnd, _) = fixture(1);
        settle(hwnd);
        let mask = SopRect {
            x: 8,
            y: 8,
            width: 20,
            height: 20,
        };
        update(|s| assert!(s.doc.steps[0].add_mask(mask)));
        open_link(&mut app, hwnd);
        let pin = &app.documents[1].state;
        let sync = || {
            transfer::observe(&app);
            settle(hwnd);
            read(|s| {
                assert_eq!(s.doc.steps[0].masks, [mask]);
                s.doc.steps[0].frame_ref.clone()
            })
            .unwrap()
        };
        assert!(pin
            .canvas
            .borrow_mut()
            .editor
            .crop_to(crate::crop_geometry::Rect {
                x: 40.,
                y: 0.,
                width: 100.,
                height: 100.,
            })
            .unwrap());
        assert_eq!(sync(), "step-0.png");
        assert!(pin.canvas.borrow_mut().editor.undo());
        let safe = sync();
        let flip = pin
            .canvas
            .borrow()
            .editor
            .prepare_flip(crate::raster_flip::Axis::Horizontal, |_| unreachable!())
            .unwrap()
            .unwrap()
            .compute(|| false)
            .unwrap();
        assert!(pin
            .canvas
            .borrow_mut()
            .editor
            .commit_raster_refresh(flip)
            .unwrap());
        assert_eq!(sync(), safe);
        assert_eq!(read(|s| s.status), Some(Some("sop-review-sync-failed")));
        assert!(pin.canvas.borrow_mut().editor.undo());
        assert_ne!(sync(), safe);
    });
}

#[test]
fn deep_edit_syncs_to_original_step_after_close_and_reopens_editable() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let inst = workspace_window_fixture::register();
        let host = DocumentWindow::create(inst, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(inst, host);
        let (_guard, hwnd, dir) = fixture(2);
        settle(hwnd);
        let add = |s: &State, x: f32| {
            assert!(s
                .canvas
                .borrow_mut()
                .editor
                .redact_rectangles(&[(Point { x, y: 12. }, Point { x: x + 52., y: 50. })])
                .unwrap());
        };
        open_link(&mut app, hwnd);
        assert_eq!(app.documents.len(), 2);
        let pin = &app.documents[1];
        add(&pin.state, 10.);
        transfer::observe(&app);
        settle(hwnd);
        let first = read(|s| s.doc.steps[0].frame_ref.clone()).unwrap();
        assert_ne!(first, "step-0.png");
        update(|s| s.select(1));
        fields::sync(false);
        add(&pin.state, 95.);
        DestroyWindow(pin.window.0).unwrap();
        transfer::observe(&app);
        app.documents.pop();
        settle(hwnd);
        read(|s| {
            assert_eq!(s.selected, 1);
            assert_eq!(s.doc.steps[1].frame_ref, "step-1.png");
            let step = &s.doc.steps[0];
            assert_ne!(step.frame_ref, first);
            let pixels = export::load_step(&dir, step).unwrap().pixels;
            let original = export::load_step(&dir, &s.doc.steps[1]).unwrap().pixels;
            for x in [24, 110] {
                let offset = (step.frame_size.0 as usize * 24 + x) * 4;
                assert_ne!(&pixels[offset..offset + 4], &original[offset..offset + 4]);
            }
        })
        .unwrap();
        button(hwnd, Action::Undo);
        assert_eq!(read(|s| s.doc.steps[0].frame_ref.clone()), Some(first));
        button(hwnd, Action::Redo);
        update(|s| s.select(0));
        fields::sync(false);
        jobs::refresh(hwnd);
        settle(hwnd);
        open_link(&mut app, hwnd);
        assert_eq!(
            app.documents[1]
                .state
                .canvas
                .borrow()
                .editor
                .elements()
                .len(),
            2
        );
    });
}
