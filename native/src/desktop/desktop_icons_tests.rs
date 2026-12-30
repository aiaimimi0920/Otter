//! Unit tests for `desktop_icons` direct `SysListView32` visibility toggling and fallback
//! `RestoreGate` idle gating.
use super::*;
use std::sync::atomic::Ordering;

#[test]
fn default_capture_leaves_desktop_icons_untouched() {
    let state = crate::desktop::State::new(None, false).unwrap();
    let hide = state.interaction_extras.get().hide_desktop_icons;
    assert!(!hide);
    let guard = unsafe { TempHideGuard::enter(hide) };
    assert!(!guard.active);
    assert_eq!(ICONS.with_borrow(|s| s.temp_depth), 0);
}

#[test]
fn desktop_icon_marker_requires_ownership_and_records_the_restore_method() {
    let root = crate::capture_history::store::fixture::Root::new();
    let profile = Some(root.path());
    let path = root.path().join(FLAG_FILE);
    assert!(write_flag(None).is_none());
    drop(write_flag(profile).unwrap());
    drop(write_flag(profile).expect("an owned stale marker can be renewed"));
    assert_eq!(read_flag(profile), Some(HideMethod::ListViewWindow));
    remove_flag(profile);
    let mut marker = write_flag(profile).unwrap();
    marker.write_all(b"explorer\n").unwrap();
    drop(marker);
    assert_eq!(read_flag(profile), Some(HideMethod::ExplorerCommand));
    remove_flag(profile);
    assert!(!path.exists());
    let mut partial = write_flag(profile).unwrap();
    partial.write_all(b"expl").unwrap();
    discard_marker(&partial);
    drop(partial);
    assert!(!path.exists());
    std::fs::write(&path, b"unrelated").unwrap();
    assert!(write_flag(profile).is_none());
    assert_eq!(read_flag(profile), None);
    remove_flag(profile);
    assert_eq!(std::fs::read(path).unwrap(), b"unrelated");
}

#[test]
fn hide_timeout_revokes_queued_hide_before_retiring_the_marker() {
    for accepted in [true, false] {
        let root = crate::capture_history::store::fixture::Root::new();
        let profile = Some(root.path());
        let marker = write_flag(profile).unwrap();
        let mut shows = 0;
        cancel_hide(&marker, || {
            shows += 1;
            accepted
        });
        drop(marker);
        assert_eq!(shows, 1);
        assert_eq!(read_flag(profile).is_some(), !accepted);
    }
}

#[test]
fn restore_gate_holds_during_active_drag_and_restores_after_pointer_settles() {
    let t0 = Instant::now();
    let mut gate = RestoreGate::new(t0, (100, 100));
    assert!(!gate.ready(t0 + Duration::from_millis(200), (100, 100), false));
    assert!(!gate.ready(t0 + Duration::from_millis(600), (240, 180), true));
    assert!(!gate.ready(t0 + Duration::from_millis(4000), (500, 320), true));
    assert!(!gate.ready(t0 + Duration::from_millis(4050), (500, 320), false));
    assert!(gate.ready(t0 + Duration::from_millis(4270), (500, 320), false));

    let mut gate2 = RestoreGate::new(t0, (100, 100));
    assert!(!gate2.ready(t0 + Duration::from_millis(500), (300, 200), true));
    assert!(!gate2.ready(t0 + Duration::from_millis(550), (300, 200), false));
    assert!(!gate2.ready(t0 + Duration::from_millis(740), (302, 201), false));
    assert!(gate2.ready(t0 + Duration::from_millis(820), (302, 201), false));
}

#[test]
fn direct_list_view_hide_toggles_child_visibility_without_touching_parent_window() {
    let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, usize)>(1);
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let stop_worker = std::sync::Arc::clone(&stop);
    let owner = std::thread::spawn(move || unsafe {
        let parent = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("defview-parent"),
            WS_POPUP | WS_VISIBLE,
            -2000,
            -2000,
            32,
            32,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let child = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("listview-child"),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            32,
            32,
            Some(parent),
            None,
            None,
            None,
        )
        .unwrap();
        tx.send((parent.0 as usize, child.0 as usize)).unwrap();
        let mut msg = MSG::default();
        while !stop_worker.load(Ordering::Acquire) {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = DestroyWindow(parent);
    });
    let (raw_parent, raw_child) = rx.recv().unwrap();
    let parent = HWND(raw_parent as *mut _);
    let child = HWND(raw_child as *mut _);
    unsafe {
        assert!(IsWindowVisible(parent).as_bool());
        assert!(IsWindowVisible(child).as_bool());
        assert_eq!(hide_list_view_direct(child, false), Some(true));
        assert!(
            IsWindowVisible(parent).as_bool(),
            "parent SHELLDLL_DefView must remain visible to preserve desktop wallpaper"
        );
        assert!(!IsWindowVisible(child).as_bool());
        let _ = ShowWindowAsync(child, SW_SHOW);
        for _ in 0..25 {
            if IsWindowVisible(child).as_bool() {
                break;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(IsWindowVisible(child).as_bool());
    }
    stop.store(true, Ordering::Release);
    owner.join().unwrap();
}
