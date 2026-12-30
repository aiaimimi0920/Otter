//! Real modeless windows and workers, isolated from the user's input and files.
use super::{fixture::*, *};
use crate::{
    desktop::{
        application::{self, Application},
        capture_history_ui, workspace_window_fixture,
    },
    session_library::Kind,
};
use std::time::{Duration, Instant};

unsafe fn open(page: Page) -> Application {
    let mut app = application::chrome::tests::app();
    let png = crate::loom_base64::encode_png_data_url(
        application::smoke::image_fixture::PNG,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let entries: Vec<_> = ["alpha", "bravo", "charlie"].into_iter().map(|id| serde_json::json!({
        "entryId": id, "sourceStickerId": format!("old-{id}"), "createdAt": "legacy",
        "snapshot": {"id": format!("old-{id}"), "src": png.as_str(), "x": 0, "y": 0, "w": 32, "h": 32}
    })).collect();
    app.restored_session.as_mut().unwrap().original = serde_json::to_vec(&serde_json::json!({
        "stickers": [], "links": [], "recycleBin": entries, "referenceLibrary": entries
    }))
    .unwrap()
    .into();
    app.sync_frozen_menu();
    capture_history_ui::open_library(&app.documents[0].state, page);
    app.process_capture_history(false);
    let w = app.history_window.as_mut().unwrap();
    let hwnd = w.handle().unwrap();
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    assert_eq!(w.page(), page);
    assert_eq!(caption(hwnd), crate::ui_text::text(page.title()));
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.state.library.as_ref().unwrap().rows.borrow().thumbs.len() != 3 {
        assert!(Instant::now() < deadline, "{page:?}: thumbnail timeout");
        w.update().unwrap();
        std::thread::yield_now();
    }
    assert_eq!(w.state.filter.borrow().shots, [0, 1, 2]);
    app
}

unsafe fn select_and_click(app: &mut Application, remove: bool) {
    let w = app.history_window.as_ref().unwrap();
    let hwnd = w.handle().unwrap();
    let edit = assert_search_is_only_child(hwnd);
    let lib = w.state.library.as_ref().unwrap();
    grid_nav::update_selection(&w.state, 0, true, false);
    SetWindowTextW(edit, w!("bravo")).unwrap();
    assert_eq!(w.state.filter.borrow().shots, [1]);
    assert!(w.state.grid.borrow().selected.is_empty());
    SetWindowTextW(edit, w!("不存在")).unwrap();
    assert!(w.state.filter.borrow().shots.is_empty());
    assert_eq!(
        lib.empty(w.state.filter.borrow().filtered),
        "library-no-matches"
    );
    SetWindowTextW(edit, w!("")).unwrap();
    let (_restore, mut keys) = clear_keys();
    keys[VK_CONTROL.0 as usize] = 0x80;
    SetKeyboardState(&keys).unwrap();
    let metrics = layout::Metrics::compute(hwnd, &w.state).unwrap();
    // Choose charlie then alpha: only the recycle view reverses storage order.
    for rank in if w.page() == Page::Recycle {
        [0, 2]
    } else {
        [2, 0]
    } {
        click_rect(hwnd, metrics.shot_rect(rank, 0));
    }
    keys[VK_CONTROL.0 as usize] = 0;
    SetKeyboardState(&keys).unwrap();
    let metrics = layout::Metrics::compute(hwnd, &w.state).unwrap();
    click_rect(hwnd, metrics.footer_button(remove));
    {
        let view = app.capture_history.view.borrow();
        let Some((_, Action::Frozen(rows))) = &view.action else {
            panic!("missing batch")
        };
        assert_eq!(
            rows.iter()
                .map(|row| row.entry_id.as_str())
                .collect::<Vec<_>>(),
            ["charlie", "alpha"]
        );
        assert!(rows.iter().all(|row| row.remove == remove));
    }
    app.process_capture_history(false);
}

unsafe fn settle(app: &mut Application) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.process_restore(false).unwrap();
        app.process_frozen_menu(false).unwrap();
        let queue = app.frozen_library.borrow();
        if app.restore_job.is_none()
            && app.save_job.is_none()
            && queue.request.is_none()
            && queue.batch.is_empty()
        {
            return;
        }
        assert!(Instant::now() < deadline, "library action timeout");
        std::thread::yield_now();
    }
}

#[test]
fn library_windows_submit_ordered_restore_and_scoped_batch_delete() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        for (page, remove) in [
            (Page::Recycle, false),
            (Page::Favorites, false),
            (Page::Recycle, true),
            (Page::Favorites, true),
        ] {
            let mut app = open(page);
            select_and_click(&mut app, remove);
            if remove {
                assert!(app.save_job.is_some());
            } else {
                let queue = app.frozen_library.borrow();
                assert_eq!(queue.request.as_ref().unwrap().choice.entry_id, "charlie");
                assert_eq!(queue.batch.len(), 1);
                assert_eq!(queue.batch.front().unwrap().choice.entry_id, "alpha");
            }
            settle(&mut app);
            assert_eq!(
                app.documents.len(),
                if remove { 1 } else { 3 },
                "{page:?} remove={remove}"
            );
            let source = &app.restored_session.as_ref().unwrap().original;
            for (other, kind) in [
                (Page::Recycle, Kind::RecycleBin),
                (Page::Favorites, Kind::ReferenceLibrary),
            ] {
                let data = crate::session_library::decode(source, kind).unwrap();
                let ids: Vec<&str> = data.entries().iter().map(|e| e.entry_id.as_ref()).collect();
                if page == other && (remove || page == Page::Recycle) {
                    assert_eq!(ids, ["bravo"], "{page:?} remove={remove}");
                } else {
                    assert_eq!(
                        ids,
                        ["alpha", "bravo", "charlie"],
                        "{page:?} remove={remove}"
                    );
                }
            }
            app.shutdown();
        }
    });
}

#[test]
fn changed_session_cannot_retarget_library_actions_and_ctrl_h_reopens_history_after_ime() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let mut app = open(Page::Recycle);
        let w = app.history_window.as_ref().unwrap();
        let hwnd = w.handle().unwrap();
        let edit = assert_search_is_only_child(hwnd);
        let stale = grid_nav::delete_action(&w.state, 0).unwrap();
        let origin = w.state.origin.clone();
        let record = app.restored_session.as_mut().unwrap();
        record.original = record.original.to_vec().into();
        let replacement = record.original.clone();
        app.sync_frozen_menu();
        assert!(app.apply_history(&origin, stale).is_err());
        assert!(app.save_job.is_none());
        assert!(app
            .restored_session
            .as_ref()
            .unwrap()
            .original
            .same_storage(&replacement));
        let (_restore, mut keys) = clear_keys();
        keys[VK_CONTROL.0 as usize] = 0x80;
        SetKeyboardState(&keys).unwrap();
        let msg = MSG {
            hwnd: edit,
            message: WM_KEYDOWN,
            wParam: WPARAM(b'H' as usize),
            ..Default::default()
        };
        SendMessageW(edit, WM_IME_STARTCOMPOSITION, None, None);
        assert!(!app.history_window.as_ref().unwrap().translate(&msg));
        assert!(app.capture_history.view.borrow().open.is_none());
        SendMessageW(edit, WM_IME_ENDCOMPOSITION, None, None);
        assert!(app.history_window.as_ref().unwrap().translate(&msg));
        app.process_capture_history(false);
        assert_eq!(app.history_window.as_ref().unwrap().page(), Page::History);
        assert!(!IsWindow(Some(edit)).as_bool());
        app.shutdown();
    });
}
