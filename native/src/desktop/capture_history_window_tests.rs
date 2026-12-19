//! Hidden virtual-grid CaptureHistory tests: single EDIT child, zero-MoveWindow scroll, multi-select, keyboard, language refresh.
use super::fixture::*;
use super::*;
use crate::desktop::workspace_window_fixture::with_private_input_desktop;

#[test]
fn single_search_child_virtual_grid_actions_zero_move_scroll_and_close() {
    with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let (_restore, mut keys) = clear_keys();
        let source = make_source();
        let shared: Shared = Default::default();
        shared
            .borrow_mut()
            .color(crate::stroke_style::Color(1, 2, 3));
        screenshot(&shared, "s1", &sample_image(480, 240, [0, 0, 255, 255]), 1);
        screenshot(&shared, "s2", &sample_image(320, 180, [0, 255, 0, 255]), 2);
        let mut window = Window::new(source.0, origin("fixture"), shared.clone()).unwrap();
        decode_all(&shared);
        window.update().unwrap();
        let snapshot = window.state.data.borrow().clone();
        let hwnd = window.handle().unwrap();
        let edit = assert_search_is_only_child(hwnd);

        SetWindowTextW(edit, &HSTRING::from("480 1970")).unwrap();
        assert_eq!(window.state.filter.borrow().shots.len(), 1);
        assert!(window.state.filter.borrow().colors.is_empty());
        SetWindowTextW(edit, w!("")).unwrap();

        let m = layout::Metrics::compute(hwnd, &window.state).unwrap();
        click_rect(hwnd, m.color_rect(0, 0));
        assert!(
            matches!(shared.borrow_mut().action.take(), Some((_, Action::Color(_, hex))) if hex == "#010203")
        );
        click_rect(hwnd, m.shot_rect(0, 0));
        assert!(
            matches!(shared.borrow_mut().action.take(), Some((_, Action::Reuse(key, _))) if Arc::ptr_eq(&key, &snapshot.screenshots[0].key))
        );
        click_rect(hwnd, m.delete_rect(m.shot_rect(0, 0)));
        assert!(
            matches!(shared.borrow_mut().action.take(), Some((_, Action::Delete(key))) if Arc::ptr_eq(&key, &snapshot.screenshots[0].key))
        );

        keys[VK_CONTROL.0 as usize] = 0x80;
        SetKeyboardState(&keys).unwrap();
        click_rect(hwnd, m.shot_rect(0, 0));
        click_rect(hwnd, m.shot_rect(1, 0));
        assert_eq!(window.state.grid.borrow().selected.len(), 2);
        keys[VK_CONTROL.0 as usize] = 0;
        SetKeyboardState(&keys).unwrap();
        let m_sel = layout::Metrics::compute(hwnd, &window.state).unwrap();
        click_rect(hwnd, m_sel.footer_button(false));
        assert!(
            matches!(shared.borrow_mut().action.take(), Some((_, Action::ReuseBatch(items))) if items.len() == 2)
        );

        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            400,
            180,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        let probe = MoveProbe::new(edit);
        wheel(hwnd, -60);
        assert_eq!(window.state.scroll.get(), 0);
        wheel(hwnd, -60);
        assert!(window.state.scroll.get() > 0);
        SendMessageW(hwnd, WM_VSCROLL, Some(WPARAM(SB_BOTTOM.0 as usize)), None);
        assert_eq!(
            probe.moves.get(),
            0,
            "scrolling must perform 0 MoveWindow calls"
        );

        window.state.scroll.set(i32::MAX);
        shared.borrow_mut().status = Some("updated status".into());
        window.update().unwrap();
        assert!(window.state.scroll.get() < i32::MAX);
        shared
            .borrow_mut()
            .color(crate::stroke_style::Color(4, 5, 6));
        window.update().unwrap();
        assert!(window.state.scroll.get() < i32::MAX);
        drop(probe);

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SendMessageW(hwnd, WM_CLOSE, None, None);
        assert!(!IsWindowVisible(hwnd).as_bool() && window.handle().is_some());
        drop(window);
        assert!(!IsWindow(Some(hwnd)).as_bool() && IsWindow(Some(source.0)).as_bool());
    });
}

#[test]
fn keyboard_navigation_and_language_refresh_preserve_state() {
    use crate::ui_text::DisplayLanguage;
    with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let (_restore, mut keys) = clear_keys();
        let source = make_source();
        let shared: Shared = Default::default();
        screenshot(&shared, "k1", &sample_image(8, 8, [0, 0, 255, 255]), 1);
        screenshot(&shared, "k2", &sample_image(8, 8, [0, 255, 0, 255]), 2);
        shared.borrow_mut().status = Some("existing event snapshot".into());
        let mut window = Window::new(source.0, origin("fixture"), shared.clone()).unwrap();
        decode_all(&shared);
        window.update().unwrap();
        let hwnd = window.handle().unwrap();
        let edit = GetDlgItem(Some(hwnd), search::ID as i32).unwrap();
        let probe = MoveProbe::new(edit);

        assert!(grid_nav::key_down(
            hwnd,
            &window.state,
            WPARAM(VK_TAB.0 as usize)
        ));
        assert_eq!(window.state.grid.borrow().focus, grid::Focus::Card(0));
        keys[VK_CONTROL.0 as usize] = 0x80;
        SetKeyboardState(&keys).unwrap();
        assert!(grid_nav::key_down(
            hwnd,
            &window.state,
            WPARAM(b'A' as usize)
        ));
        assert_eq!(window.state.grid.borrow().selected.len(), 2);
        assert!(grid_nav::key_down(
            hwnd,
            &window.state,
            WPARAM(VK_RETURN.0 as usize)
        ));
        assert!(matches!(
            shared.borrow_mut().action.take(),
            Some((_, Action::ReuseBatch(items))) if items.len() == 2
        ));
        keys[VK_CONTROL.0 as usize] = 0;
        SetKeyboardState(&keys).unwrap();
        assert!(grid_nav::key_down(
            hwnd,
            &window.state,
            WPARAM(VK_RETURN.0 as usize)
        ));
        assert!(matches!(
            shared.borrow_mut().action.take(),
            Some((_, Action::Reuse(_, _)))
        ));
        assert!(grid_nav::key_down(
            hwnd,
            &window.state,
            WPARAM(VK_DELETE.0 as usize)
        ));
        assert!(matches!(
            shared.borrow_mut().action.take(),
            Some((_, Action::Delete(_)))
        ));

        let snapshot = window.state.data.borrow().clone();
        let revision = window.revision;
        window.state.scroll.set(12345);
        for (language, expected) in [
            (DisplayLanguage::English, "History"),
            (DisplayLanguage::SimplifiedChinese, "历史记录"),
            (DisplayLanguage::English, "History"),
        ] {
            window.refresh_language(language).unwrap();
            assert_eq!(caption(hwnd), expected);
            assert_ne!(
                GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_DLGMODALFRAME.0,
                0
            );
            assert_eq!(
                GetWindowLongW(hwnd, GWL_STYLE) as u32 & (WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0),
                0
            );
            assert_eq!(window.state.scroll.get(), 12345);
            assert_eq!(window.revision, revision);
            assert!(Arc::ptr_eq(&snapshot, &window.state.data.borrow()));
            assert_eq!(&*window.state.status.borrow(), "existing event snapshot");
            assert_eq!(probe.moves.get(), 0);
        }
        drop(probe);
    });
}

#[test]
fn batch_pin_does_not_deliver_a_subset_when_a_selected_preview_failed() {
    with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let source = make_source();
        let shared: Shared = Default::default();
        let image = sample_image(8, 8, [0, 0, 255, 255]);
        screenshot(&shared, "missing-preview", &image, 0);
        let mut window = Window::new(source.0, origin("mixed"), shared.clone()).unwrap();
        screenshot(&shared, "ready-preview", &image, 1);
        let data = shared.borrow().data.clone();
        let batch = shared.borrow().previews.batch(&data).unwrap();
        shared
            .borrow_mut()
            .previews
            .publish(batch.on_failure(), &data);
        window.update().unwrap();
        assert_eq!(
            data.screenshots
                .iter()
                .filter(|shot| shared.borrow().previews.get(shot).is_some())
                .count(),
            1,
        );
        for rank in 0..2 {
            grid_nav::update_selection(&window.state, rank, true, false);
        }
        let hwnd = window.handle().unwrap();
        let metrics = layout::Metrics::compute(hwnd, &window.state).unwrap();
        click_rect(hwnd, metrics.footer_button(false));
        assert!(matches!(
            shared.borrow_mut().action.take(),
            Some((_, Action::ReuseBatchUnavailable))
        ));
        assert_eq!(window.state.grid.borrow().selected.len(), 2);
    });
}

#[test]
fn drag_from_selected_card_collects_the_batch_but_unselected_card_drags_alone() {
    unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let source = make_source();
        let shared: Shared = Default::default();
        for rank in 0..4 {
            screenshot(
                &shared,
                &format!("drag-{rank}"),
                &sample_image(10 + rank, 10, [60, 120, 200, 255]),
                rank as u64,
            );
        }
        let mut window = Window::new(source.0, origin("drag"), shared.clone()).unwrap();
        decode_all(&shared);
        window.update().unwrap();
        for rank in [2, 0, 1] {
            grid_nav::update_selection(&window.state, rank, true, false);
        }
        let collect = |rank| drag::collect_inputs(&window.state, rank, Default::default());
        assert_eq!(collect(Some(0)).len(), 3);
        assert_eq!(collect(Some(3)).len(), 1);
        assert_eq!(collect(None).len(), 3);
        drop(window);
    }
}

#[test]
fn scrollbar_track_click_and_thumb_drag_scroll_history_window_without_card_action() {
    with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let (_restore, mut keys) = clear_keys();
        let source = make_source();
        let shared: Shared = Default::default();
        for rank in 0..12 {
            screenshot(
                &shared,
                &format!("sb-{rank}"),
                &sample_image(64, 48, [30, 90, 210, 255]),
                rank as u64 + 1,
            );
        }
        let mut window = Window::new(source.0, origin("sb"), shared.clone()).unwrap();
        decode_all(&shared);
        window.update().unwrap();
        let hwnd = window.handle().unwrap();
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            400,
            220,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();

        let m = layout::Metrics::compute(hwnd, &window.state).unwrap();
        let (track, _thumb, travel) = m
            .scrollbar_metrics(0)
            .expect("overflowing grid has scrollbar");
        let x = (track.left + track.right) / 2;

        // Track click below thumb pages down and invokes no card action.
        click_rect(
            hwnd,
            layout::rect(x - 1, track.bottom - 6, x + 1, track.bottom - 2),
        );
        let paged = window.state.scroll.get();
        assert!(paged > 0 && paged < m.max_scroll);
        assert!(shared.borrow().action.is_none());

        // Dragging thumb all the way down reaches max_scroll and releases capture cleanly.
        window.state.scroll.set(0);
        let (_, thumb, _) = m.scrollbar_metrics(0).unwrap();
        let start_y = (thumb.top + thumb.bottom) / 2;
        keys[VK_LBUTTON.0 as usize] = 0x80;
        SetKeyboardState(&keys).unwrap();
        let pack =
            |px: i32, py: i32| LPARAM(((py as u16 as u32) << 16 | px as u16 as u32) as isize);
        SendMessageW(
            hwnd,
            WM_LBUTTONDOWN,
            Some(WPARAM(1)),
            Some(pack(x, start_y)),
        );
        assert_eq!(GetCapture(), hwnd);
        SendMessageW(
            hwnd,
            WM_MOUSEMOVE,
            Some(WPARAM(1)),
            Some(pack(x - 40, start_y + travel + 30)),
        );
        assert_eq!(window.state.scroll.get(), m.max_scroll);
        keys[VK_LBUTTON.0 as usize] = 0;
        SetKeyboardState(&keys).unwrap();
        SendMessageW(
            hwnd,
            WM_LBUTTONUP,
            Some(WPARAM(0)),
            Some(pack(x - 40, start_y + travel)),
        );
        assert_ne!(GetCapture(), hwnd);
        assert!(shared.borrow().action.is_none());

        // Capture loss mid-drag clears both scroll_drag and scroll_hover highlight.
        window.state.scroll.set(0);
        SendMessageW(
            hwnd,
            WM_LBUTTONDOWN,
            Some(WPARAM(1)),
            Some(pack(x, start_y)),
        );
        assert!(window.state.grid.borrow().scroll_drag.is_some());
        assert!(window.state.grid.borrow().scroll_hover);
        SendMessageW(hwnd, WM_CAPTURECHANGED, Some(WPARAM(0)), Some(LPARAM(0)));
        assert!(window.state.grid.borrow().scroll_drag.is_none());
        assert!(!window.state.grid.borrow().scroll_hover);
        drop(window);
    });
}
