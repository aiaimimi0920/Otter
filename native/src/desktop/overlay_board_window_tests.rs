//! Real private HWND lifecycle; only composition creation is injected.
use super::*;

#[test]
fn screen_board_starts_undocked_and_exit_closes_without_a_pin() {
    use crate::desktop::overlay_board_strip::ID_EXIT;
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 1024,
            bottom: 768,
        };
        let session =
            OverlayWindowSession::spawn(HWND::default(), bounds, true, true, true).unwrap();
        let strip = session.state.strip.borrow().clone().unwrap();
        strip.tick_auto_collapse(0);
        strip.tick_auto_collapse(2100);
        let snap = (*strip.drag_raw).snap.get();
        assert!(snap.edge.is_none() && !snap.collapsed && snap.origin.y >= 14);
        assert!(IsWindowVisible(strip.panel).as_bool());
        assert!(
            IsWindowEnabled(GetDlgItem(Some(strip.panel), i32::from(ID_EXIT)).unwrap()).as_bool()
        );
        SendMessageW(
            session.canvas_hwnd(),
            STRIP_EXEC_MSG,
            Some(WPARAM(ID_EXIT.into())),
            Some(LPARAM(0)),
        );
        assert!(session.is_closed());
        assert!(session.take_save_pin_snapshot().is_none());
    });
}

#[test]
fn screen_board_menu_only_arms_at_idle_and_reuses_board_actions() {
    use crate::desktop::overlay_board::{ID_CLEAR, ID_SAVE_PIN};
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 480,
            bottom: 240,
        };
        let session =
            OverlayWindowSession::spawn(HWND::default(), bounds, true, true, true).unwrap();
        let st = &session.state;
        let strip = st.strip.borrow().clone().unwrap();
        let send = |msg, flags, x| {
            SendMessageW(
                session.canvas_hwnd(),
                msg,
                Some(WPARAM(flags)),
                Some(LPARAM((x | (85 << 16)) as isize)),
            );
        };
        send(WM_RBUTTONDOWN, 2, 50);
        assert!(st.pointer.context_armed.get());
        send(WM_CANCELMODE, 0, 50);
        assert!(!st.pointer.context_armed.get());
        send(WM_LBUTTONDOWN, 1, 50);
        send(WM_RBUTTONDOWN, 3, 60);
        assert!(!st.pointer.context_armed.get());
        send(WM_RBUTTONUP, 1, 60);
        send(WM_LBUTTONUP, 0, 80);
        assert!(!st.board.borrow().has_ink());
        let act = |id: u16| pointer::apply_context(st, &strip, id.into());
        let menu =
            || pointer::menu_items(&st.board.borrow(), IsWindowVisible(strip.panel).as_bool());
        assert!(!menu()[2].enabled && menu()[4].separator);
        act(pointer::TOOLBAR);
        assert!(!menu()[1].checked);
        act(0x56);
        assert!(menu()[0].checked && menu()[1].checked);
        act(0x56);
        send(WM_LBUTTONDOWN, 1, 50);
        send(WM_LBUTTONUP, 0, 110);
        assert!(menu()[2].enabled);
        act(ID_CLEAR);
        assert!(!st.board.borrow().has_ink());
        act(ID_SAVE_PIN);
        assert!(session.is_closed());
        assert!(session
            .take_save_pin_snapshot()
            .unwrap()
            .elements()
            .is_empty());
    });
}

#[test]
fn failed_composition_initialization_destroys_the_unpublished_board_window() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let owned = Cell::new(HWND::default());
        let result = OverlayWindowSession::spawn_with_canvas(
            HWND::default(),
            RECT {
                left: 0,
                top: 0,
                right: 64,
                bottom: 64,
            },
            false,
            false,
            false,
            |canvas, _| {
                owned.set(canvas);
                assert!(IsWindow(Some(canvas)).as_bool());
                assert!(!IsWindowVisible(canvas).as_bool());
                Err(E_FAIL.into())
            },
        );
        assert_eq!(result.err().unwrap().code(), E_FAIL);
        assert!(!owned.get().is_invalid());
        assert!(!IsWindow(Some(owned.get())).as_bool());
    });
}

#[test]
fn failed_strip_preparation_destroys_both_windows_without_closing_owner() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 240,
            bottom: 160,
        };
        let session =
            OverlayWindowSession::spawn(HWND::default(), bounds, false, true, true).unwrap();
        let owner = session.canvas_hwnd();
        let mut windows = None;
        let result = OverlayStrip::spawn_with_prepare(
            owner,
            StripPlacement::AttachedPin,
            false,
            &OverlayBoard::new(),
            |strip| {
                let pair = [strip.panel, strip.tab_hwnd];
                assert!(pair.into_iter().all(|hwnd| IsWindow(Some(hwnd)).as_bool()));
                windows = Some(pair);
                Err(E_ABORT.into())
            },
        );
        assert_eq!(result.err().unwrap().code(), E_ABORT);
        assert!(windows
            .unwrap()
            .into_iter()
            .all(|hwnd| !IsWindow(Some(hwnd)).as_bool()));
        assert!(IsWindow(Some(owner)).as_bool());
    });
}

#[test]
fn whiteboard_capture_pin_button_names_the_actual_action_in_both_languages() {
    use crate::desktop::{overlay_board::ID_SAVE_PIN, overlay_board_strip::strip_items};
    use crate::ui_text::{self, DisplayLanguage};
    struct RestoreLanguage(DisplayLanguage);
    impl Drop for RestoreLanguage {
        fn drop(&mut self) {
            ui_text::set_language(self.0);
        }
    }

    let _restore = RestoreLanguage(ui_text::current_language());
    for (language, expected) in [
        (DisplayLanguage::English, "Capture screen as pin"),
        (DisplayLanguage::SimplifiedChinese, "截屏并创建贴图"),
    ] {
        ui_text::set_language(language);
        let label = |show| {
            strip_items(show, true)
                .into_iter()
                .find_map(|item| match item {
                    neuro_mini_ui::Item::Button(button) if button.id == ID_SAVE_PIN => {
                        Some(button.label)
                    }
                    _ => None,
                })
        };
        assert_eq!(label(true), Some(expected), "{language:?}");
        assert_eq!(label(false), None, "{language:?}");
    }
}

#[test]
fn interrupted_strip_drag_cannot_move_the_toolbar_or_release_another_windows_capture() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let session = OverlayWindowSession::spawn(
            HWND::default(),
            RECT {
                left: 0,
                top: 0,
                right: 240,
                bottom: 160,
            },
            false,
            true,
            true,
        )
        .unwrap();
        let other = session.canvas_hwnd();
        let strip = session.state.strip.borrow().clone().unwrap();
        let h = strip.panel;
        let send = |msg, x: isize, y: isize| {
            SendMessageW(h, msg, Some(WPARAM(1)), Some(LPARAM(x | (y << 16))));
        };
        let rect = || {
            let mut r = RECT::default();
            GetWindowRect(h, &mut r).unwrap();
            r
        };
        let original = rect();
        for cancel in [WM_CANCELMODE, WM_CAPTURECHANGED] {
            send(WM_LBUTTONDOWN, 2, 2);
            assert_eq!(GetCapture(), h);
            assert!((*strip.drag_raw).dragging.get().is_some());
            if cancel == WM_CANCELMODE {
                SendMessageW(h, WM_CANCELMODE, None, None);
                assert_ne!(GetCapture(), h);
            }
            SetCapture(other);
            assert_eq!(GetCapture(), other);
            assert!((*strip.drag_raw).dragging.get().is_none(), "{cancel:#x}");
            send(WM_MOUSEMOVE, 90, 90);
            send(WM_LBUTTONUP, 90, 90);
            assert_eq!(rect(), original, "{cancel:#x}");
            assert_eq!(GetCapture(), other);
            ReleaseCapture().unwrap();
        }
    });
}

#[test]
fn interrupted_pointer_gestures_discard_drafts_without_undoing_committed_ink() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 240,
            bottom: 160,
        };
        let session =
            OverlayWindowSession::spawn(HWND::default(), bounds, false, true, true).unwrap();
        let other =
            OverlayWindowSession::spawn(HWND::default(), bounds, false, true, true).unwrap();
        let h = session.canvas_hwnd();
        let state = &session.state;
        let send = |msg, flags, x: isize, y: isize| {
            SendMessageW(h, msg, Some(WPARAM(flags)), Some(LPARAM(x | (y << 16))));
        };
        let start = || {
            send(WM_LBUTTONDOWN, 1, 30, 25);
            assert_eq!(GetCapture(), h);
            send(WM_MOUSEMOVE, 1, 55, 45);
            assert!(state.board.borrow().editor().draft().is_some());
        };
        let finish = || send(WM_LBUTTONUP, 0, 80, 60);

        start();
        finish();
        assert_ne!(GetCapture(), h);
        let stamp = {
            let board = state.board.borrow();
            assert_eq!(board.editor().elements().len(), 1);
            board.editor().document_stamp()
        };

        for cancel in [WM_CANCELMODE, WM_CAPTURECHANGED] {
            start();
            if cancel == WM_CANCELMODE {
                SendMessageW(h, WM_CANCELMODE, None, None);
                assert_ne!(GetCapture(), h);
            } else {
                SetCapture(other.canvas_hwnd());
                assert_eq!(GetCapture(), other.canvas_hwnd());
                ReleaseCapture().unwrap();
            }
            assert!(
                state.board.borrow().editor().draft().is_none(),
                "cancel message {cancel:#x} must discard the unfinished stroke"
            );
            finish(); // A queued release after cancellation cannot commit.
            let board = state.board.borrow();
            assert!(stamp.matches(board.editor()), "cancel message {cancel:#x}");
        }
    });
}

#[test]
fn board_clear_roundtrips_all_strokes_through_canvas_and_strip_shortcuts() {
    use crate::desktop::overlay_board::ID_CLEAR;

    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 240,
            bottom: 160,
        };
        let session =
            OverlayWindowSession::spawn(HWND::default(), bounds, true, true, true).unwrap();
        let hwnd = session.canvas_hwnd();
        let panel = session.state.strip.borrow().as_ref().unwrap().panel;
        let button = |id: u16| GetDlgItem(Some(panel), i32::from(id)).unwrap();
        let enabled = |id| IsWindowEnabled(button(id)).as_bool();
        let send = |msg, flags, lp| {
            SendMessageW(hwnd, msg, Some(WPARAM(flags)), Some(LPARAM(lp)));
        };
        let ink = || {
            session
                .state
                .board
                .borrow()
                .editor()
                .elements()
                .iter()
                .map(|s| (s.annotation_id().to_owned(), s.points.clone(), s.style()))
                .collect::<Vec<_>>()
        };
        for y in [25isize, 60] {
            send(WM_LBUTTONDOWN, 1, 30 | (y << 16));
            send(WM_LBUTTONUP, 0, 80 | (y << 16));
        }
        let before = ink();
        let style = session.state.board.borrow().editor().style();
        assert_eq!(before.len(), 2);
        assert!(enabled(ID_CLEAR));

        // A queued button command must discard a new draft, not include it in undo.
        SendMessageW(button(ID_CLEAR), BM_CLICK, None, None);
        let mut msg = MSG::default();
        while PeekMessageW(
            &mut msg,
            Some(hwnd),
            STRIP_EXEC_MSG,
            STRIP_EXEC_MSG,
            PM_REMOVE,
        )
        .as_bool()
        {
            if msg.wParam.0 == usize::from(ID_CLEAR) {
                break;
            }
            DispatchMessageW(&msg);
        }
        assert_eq!(msg.wParam.0, usize::from(ID_CLEAR));
        send(WM_LBUTTONDOWN, 1, 30 | (90 << 16));
        assert!(session.state.board.borrow().editor().draft().is_some());
        DispatchMessageW(&msg);
        send(WM_LBUTTONUP, 0, 80 | (90 << 16));
        assert!(session.state.board.borrow().editor().draft().is_none());
        assert!(ink().is_empty());
        assert!(!enabled(ID_CLEAR));
        assert!(enabled(0x1007));
        assert!(!enabled(0x1008));
        send(STRIP_EXEC_MSG, usize::from(ID_CLEAR), 0); // stale repeat

        // Simulate modifiers on the private desktop thread only, never the user's keyboard.
        struct Keys([u8; 256]);
        impl Drop for Keys {
            fn drop(&mut self) {
                unsafe { SetKeyboardState(&self.0).unwrap() };
            }
        }
        let key = |vk: u8, ctrl| {
            let mut original = [0; 256];
            GetKeyboardState(&mut original).unwrap();
            let _restore = Keys(original);
            let mut held = [0; 256];
            if ctrl {
                held[VK_CONTROL.0 as usize] = 0x80;
            }
            SetKeyboardState(&held).unwrap();
            send(WM_KEYDOWN, usize::from(vk), 0);
        };
        key(b'Z', false);
        assert!(ink().is_empty());
        key(b'Z', true);
        assert_eq!(ink(), before);
        assert!(enabled(ID_CLEAR) && enabled(0x1008));
        key(b'Y', true);
        assert!(ink().is_empty());
        assert_eq!(session.state.board.borrow().editor().style(), style);

        // The outer loop also forwards shortcuts when focus is on the strip.
        assert!(session.dispatch_global_key(usize::from(b'Z'), true));
        assert_eq!(ink(), before);
        assert!(session.dispatch_global_key(usize::from(b'Z'), true));
        assert_eq!(ink(), before[..1]);
        assert!(session.dispatch_global_key(usize::from(b'Y'), true));
        assert_eq!(ink(), before);
        assert!(session.dispatch_global_key(usize::from(b'Y'), true));
        assert!(ink().is_empty());
    });
}

#[test]
fn nested_canvas_dispatch_survives_session_drop_and_cannot_publish_after_close() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let session = OverlayWindowSession::spawn(
            HWND::default(),
            RECT {
                left: 0,
                top: 0,
                right: 240,
                bottom: 160,
            },
            true,
            true,
            true,
        )
        .unwrap();
        let hwnd = session.canvas_hwnd();
        let state = Rc::downgrade(&session.state);
        // Use the same ownership path as the HWND procedure. The injected
        // nested callback retires the owning session as recording stop does.
        with_canvas_state(hwnd, move |dispatch| {
            with_canvas_state(hwnd, |_| drop(session)).unwrap();
            assert!(dispatch.closed.get());
            assert!(!IsWindow(Some(hwnd)).as_bool());
            dispatch.apply_outcome(BoardOutcome::SavePin, true);
            assert!(!dispatch.save_pin_requested.get());
        })
        .unwrap();
        assert!(state.upgrade().is_none());
    });
}
