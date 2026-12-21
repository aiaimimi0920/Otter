//! Visibility regressions for ordinary capture; owned windows and synthetic pixels only, without desktop capture or global input injection.
use super::*;

unsafe fn window(visible: bool) -> crate::desktop::Window {
    let window = crate::desktop::Window(
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("capture visibility fixture"),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            None,
            None,
        )
        .unwrap(),
    );
    if visible {
        let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
    }
    window
}

#[test]
fn normal_capture_keeps_existing_windows_visible_on_cancel_failure_and_delivery() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let state = State::new(None, true).unwrap();
        let first = window(true);
        let second = window(true);
        let hidden = window(false);
        let windows = [first.0, second.0, hidden.0];
        *state.capture_windows.borrow_mut() = windows.to_vec();
        let assert_visibility = || {
            assert!(IsWindowVisible(first.0).as_bool());
            assert!(IsWindowVisible(second.0).as_bool());
            assert!(!IsWindowVisible(hidden.0).as_bool());
        };
        let stamp = state.canvas.borrow().editor.document_stamp();
        run_positioned(first.0, &state, true, || {
            assert_visibility();
            Ok(None)
        })
        .unwrap();
        assert_visibility();
        assert!(state.open_job.borrow().is_none());
        let failure = run_positioned(first.0, &state, true, || {
            assert_visibility();
            Err(Error::new(E_FAIL, "Injected visible capture failure"))
        });
        assert_eq!(failure.unwrap_err().code(), E_FAIL);
        assert_visibility();
        assert!(state.open_job.borrow().is_none());
        run_positioned(first.0, &state, true, || {
            assert_visibility();
            Ok(Some((
                Image {
                    width: 1,
                    height: 1,
                    pixels: vec![0, 0, 255, 255].into(),
                },
                Some(POINT { x: -30, y: 10 }),
            )))
        })
        .unwrap();
        super::super::open_job::finish(first.0, &state, true);
        assert_visibility();
        assert!(stamp.matches(&state.canvas.borrow().editor));
        let documents = state.new_pin.borrow_mut().take().unwrap();
        assert_eq!(documents.len(), 1);
        assert_eq!(documents[0].image.pixels.as_ref(), &[0, 0, 255, 255]);
    }
}

#[test]
fn replace_region_rechecks_document_after_selection_and_after_discard_prompt() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let state = State::new(None, true).unwrap();
        let host = window(false);
        for change_during_prompt in [false, true] {
            let prompted = std::cell::Cell::new(false);
            let result = run_delivery(host.0, &state, false, |owner| {
                dynamic::acquire_with(
                    false,
                    || {
                        if !change_during_prompt {
                            state.canvas.borrow_mut().editor = crate::editor::Editor::default();
                        }
                        Ok(Some(
                            crate::desktop::capture_boolean_mask_delivery::SelectedCapture::plain(
                                RECT::default(),
                                Intent::Pin,
                            ),
                        ))
                    },
                    owner,
                    || {
                        prompted.set(true);
                        state.canvas.borrow_mut().editor = crate::editor::Editor::default();
                        true
                    },
                    |_| panic!("A replaced document must never authorize sampling"),
                )
            });
            assert!(matches!(result, Err(error) if error.code() == E_ABORT));
            assert_eq!(prompted.get(), change_during_prompt);
            assert!(state.open_job.borrow().is_none() && state.new_pin.borrow().is_none());
        }
    }
}

#[test]
fn hidden_window_guard_preserves_hidden_state_and_tolerates_destroyed_windows() {
    unsafe {
        let window = window(false);
        let guard = Hidden::new(&[window.0, HWND::default()]);
        assert_eq!(guard.0.len(), 1);
        assert!(!IsWindowVisible(window.0).as_bool());
        drop(guard);
        assert!(!IsWindowVisible(window.0).as_bool());
        let guard = Hidden::new(&[window.0]);
        DestroyWindow(window.0).unwrap();
        drop(guard);
    }
}
