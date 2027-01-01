//! Real GetMessage/capture/timer lifecycles with injected messages, not physical-input acceptance.
use super::*;
#[path = "native_menu_tray_events_tests.rs"]
mod tray_events;
#[path = "native_menu_tray_layer_tests.rs"]
mod tray_layer;
#[path = "native_menu_tray_position_tests.rs"]
mod tray_position;
use windows::core::w;

struct Owner(HWND);
impl Owner {
    fn new() -> Self {
        Self(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("modal test"),
                WS_OVERLAPPED,
                0,
                0,
                100,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        })
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

fn tree() -> Vec<Item> {
    vec![Item {
        command: 42,
        label: "选择".into(),
        enabled: true,
        checked: false,
        radio: false,
        default: false,
        separator: false,
        children: None,
        delete: None,
        preview: None,
        thumbnail: None,
        accent: None,
    }]
}

fn start(owner: HWND, ready: impl FnOnce(HWND)) -> Result<Option<usize>> {
    run(
        owner,
        tree(),
        POINT { x: 30, y: 30 },
        unsafe { GetForegroundWindow() },
        ready,
    )
}

#[test]
fn cursor_keyboard_quit_capture_loss_and_outside_dismissal_release_capture() {
    let owner = Owner::new();
    let foreground = unsafe { GetForegroundWindow() };
    let arrow = unsafe { LoadCursorW(None, IDC_ARROW).unwrap() };
    for tray_mode in [true, false] {
        for initial in [IDC_WAIT, IDC_APPSTARTING] {
            let busy = unsafe { LoadCursorW(None, initial).unwrap() };
            let moved = std::cell::Cell::new(false);
            let result = run_updated(
                owner.0,
                tree(),
                POINT { x: 30, y: 30 },
                foreground,
                (
                    |_| {
                        unsafe { SetCursor(Some(busy)) };
                        Ok(foreground)
                    },
                    |root| unsafe {
                        assert_eq!(GetCapture(), root);
                        assert_eq!(GetCursor(), arrow);
                        SetCursor(Some(busy));
                        PostMessageW(Some(root), WM_MOUSEMOVE, WPARAM(0), LPARAM((8 << 16) | 8))
                            .unwrap();
                        PostMessageW(Some(root), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap();
                    },
                ),
                |menu| {
                    if menu.pages[0].focus.is_some() {
                        assert_eq!(unsafe { GetCursor() }, arrow);
                        moved.set(true);
                    }
                    Ok(())
                },
                tray_mode,
                320,
            )
            .unwrap();
            assert_eq!(result, None);
            assert!(moved.get());
            assert!(unsafe { GetCapture() }.is_invalid());
        }
    }

    let mut root = HWND::default();
    let result = start(owner.0, |hwnd| {
        root = hwnd;
        unsafe {
            PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(0x28), LPARAM(0)).unwrap();
            PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(0x0d), LPARAM(0)).unwrap();
        }
    })
    .unwrap();
    assert_eq!(result, Some(42));
    assert!(unsafe { GetCapture() }.is_invalid());
    assert!(!unsafe { IsWindow(Some(root)).as_bool() });

    assert_eq!(
        start(owner.0, |_| unsafe { PostQuitMessage(73) }).unwrap(),
        None
    );
    let mut message = MSG::default();
    let mut quit = None;
    for _ in 0..64 {
        if !unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            break;
        }
        if message.message == WM_QUIT {
            quit = Some(message.wParam.0);
            break;
        }
    }
    assert_eq!(quit, Some(73));
    assert!(unsafe { GetCapture() }.is_invalid());
    assert_eq!(
        start(owner.0, |_| unsafe { ReleaseCapture().unwrap() }).unwrap(),
        None
    );
    assert!(unsafe { GetCapture() }.is_invalid());

    let disposable = Owner::new();
    assert_eq!(
        start(disposable.0, |hwnd| unsafe {
            PostMessageW(
                Some(hwnd),
                WM_LBUTTONDOWN,
                WPARAM(0),
                LPARAM(((-20i16 as u16 as usize) << 16 | (-20i16 as u16 as usize)) as isize),
            )
            .unwrap();
        })
        .unwrap(),
        None
    );
    unsafe {
        SetCapture(disposable.0);
    }
    assert!(start(disposable.0, |_| panic!("Must not steal capture")).is_err());
    assert_eq!(unsafe { GetCapture() }, disposable.0);
    unsafe {
        ReleaseCapture().unwrap();
    }
    assert_eq!(
        start(disposable.0, |_| unsafe {
            DestroyWindow(disposable.0).unwrap()
        })
        .unwrap(),
        None
    );
    assert!(unsafe { GetCapture() }.is_invalid());
}

#[test]
fn cascade_hover_mnemonic_scrollbar_and_button_matching_route_through_modal_queue() {
    let owner = Owner::new();
    let mut parent = tree().remove(0);
    parent.children = Some(tree());
    let hovered = run(
        owner.0,
        vec![parent],
        POINT { x: 30, y: 30 },
        unsafe { GetForegroundWindow() },
        |root| unsafe {
            let mut anchor = RECT::default();
            GetWindowRect(root, &mut anchor).unwrap();
            let row = (28 * GetDpiForWindow(owner.0).clamp(48, 768) / 96) as i32;
            anchor.bottom = anchor.top + row;
            let mut child = RECT::default();
            CalculatePopupWindowPosition(
                &POINT {
                    x: anchor.right,
                    y: anchor.top,
                },
                &SIZE {
                    cx: anchor.right - anchor.left,
                    cy: row,
                },
                (TPM_VERTICAL | TPM_WORKAREA).0,
                Some(&anchor),
                &mut child,
            )
            .unwrap();
            let mut target = POINT {
                x: child.left + 4,
                y: child.top + 4,
            };
            assert!(ScreenToClient(root, &mut target).as_bool());
            let position =
                LPARAM(((target.y as u16 as usize) << 16 | target.x as u16 as usize) as isize);
            PostMessageW(Some(root), WM_MOUSEMOVE, WPARAM(0), LPARAM((4 << 16) | 4)).unwrap();
            PostMessageW(Some(root), WM_MOUSEMOVE, WPARAM(0), position).unwrap();
            PostMessageW(Some(root), WM_LBUTTONDOWN, WPARAM(0), position).unwrap();
            PostMessageW(Some(root), WM_LBUTTONUP, WPARAM(0), position).unwrap();
            PostMessageW(Some(root), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap();
            PostMessageW(Some(root), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap();
        },
    )
    .unwrap();
    assert_eq!(hovered, Some(42));
    assert!(unsafe { GetCapture() }.is_invalid());

    let mut mnemonics = tree();
    mnemonics[0].label = "执行(&Q)".into();
    let mnem_res = run(
        owner.0,
        mnemonics,
        POINT { x: 30, y: 30 },
        unsafe { GetForegroundWindow() },
        |root| unsafe {
            PostMessageW(Some(root), WM_CHAR, WPARAM(b'q' as usize), LPARAM(0)).unwrap();
            PostMessageW(Some(root), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap();
        },
    )
    .unwrap();
    assert_eq!(mnem_res, Some(42));
    assert!(unsafe { GetCapture() }.is_invalid());

    let items = (0..40)
        .map(|id| {
            let mut item = tree().remove(0);
            item.command = id + 100;
            item
        })
        .collect();
    let mut visible = 0;
    let scrolled = run(
        owner.0,
        items,
        POINT { x: 30, y: 30 },
        unsafe { GetForegroundWindow() },
        |root| unsafe {
            let mut bounds = RECT::default();
            GetClientRect(root, &mut bounds).unwrap();
            let row = (28 * GetDpiForWindow(owner.0).clamp(48, 768) / 96) as i32;
            visible = (bounds.bottom / row) as usize;
            let bar = crate::native_menu::scrollbar::Bar::new(
                bounds.right,
                bounds.bottom,
                row,
                40,
                visible,
                0,
            )
            .unwrap();
            let post = |message, x: i32, y: i32| {
                let point = LPARAM(((y as u16 as usize) << 16 | x as u16 as usize) as isize);
                PostMessageW(Some(root), message, WPARAM(0), point).unwrap();
            };
            post(WM_LBUTTONDOWN, bar.track.left, bar.thumb.top);
            post(WM_MOUSEMOVE, -20, bounds.bottom + 100);
            post(WM_LBUTTONUP, -20, bounds.bottom + 100);
            post(WM_LBUTTONDOWN, 4, 4);
            post(WM_LBUTTONUP, 4, 4);
            PostMessageW(Some(root), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap();
        },
    )
    .unwrap();
    assert_eq!(scrolled, Some(100 + 40 - visible));
    assert!(unsafe { GetCapture() }.is_invalid());

    for (down, up, expected) in [
        (WM_RBUTTONDOWN, WM_RBUTTONUP, Some(42)),
        (WM_LBUTTONDOWN, WM_RBUTTONUP, None),
        (WM_RBUTTONDOWN, WM_LBUTTONUP, None),
    ] {
        let result = start(owner.0, |root| unsafe {
            let point = LPARAM((4 << 16) | 4);
            PostMessageW(Some(root), down, WPARAM(0), point).unwrap();
            PostMessageW(Some(root), up, WPARAM(0), point).unwrap();
            PostMessageW(Some(root), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap();
        })
        .unwrap();
        assert_eq!(result, expected);
        assert!(unsafe { GetCapture() }.is_invalid());
    }
}

#[test]
fn menu_activation_cannot_steal_capture_acquired_during_prepare() {
    let owner = Owner::new();
    let drag = Owner::new();
    let foreground = unsafe { GetForegroundWindow() };
    let mut popup = HWND::default();
    let started = std::cell::Cell::new(false);
    let result = run_prepared(
        owner.0,
        tree(),
        POINT { x: 30, y: 30 },
        foreground,
        |hwnd| unsafe {
            popup = hwnd;
            SetCapture(drag.0);
            assert_eq!(GetCapture(), drag.0);
            Ok(foreground)
        },
        |root| unsafe {
            started.set(true);
            PostMessageW(Some(root), WM_KEYDOWN, WPARAM(0x1b), LPARAM(0)).unwrap();
        },
    );
    assert!(!started.get(), "input started over an existing drag");
    assert_eq!(result.unwrap_err().code(), E_ABORT);
    assert_eq!(unsafe { GetCapture() }, drag.0);
    assert!(!popup.is_invalid());
    assert!(!unsafe { IsWindow(Some(popup)).as_bool() });
}

#[test]
fn prepared_tray_activation_and_live_submenu_updates_preserve_owner_visibility() {
    let owner = Owner::new();
    let foreground = unsafe { GetForegroundWindow() };
    let mut root = HWND::default();
    let rejected = run_prepared(
        owner.0,
        tree(),
        POINT { x: 30, y: 30 },
        foreground,
        |hwnd| {
            root = hwnd;
            assert!(unsafe { IsWindowVisible(hwnd).as_bool() });
            assert!(!unsafe { IsWindowVisible(owner.0).as_bool() });
            Err(Error::new(E_ACCESSDENIED, "synthetic activation refusal"))
        },
        |_| panic!("Rejected activation must not start input"),
    );
    assert!(rejected.is_err());
    assert!(!unsafe { IsWindow(Some(root)).as_bool() });
    assert!(!unsafe { IsWindowVisible(owner.0).as_bool() });
    assert!(unsafe { GetCapture() }.is_invalid());

    let foreground = unsafe { GetForegroundWindow() };
    let prepared = run_prepared(
        owner.0,
        tree(),
        POINT { x: 30, y: 30 },
        foreground,
        |hwnd| {
            root = hwnd;
            assert!(!unsafe { IsWindowVisible(owner.0).as_bool() });
            Ok(foreground)
        },
        |hwnd| unsafe {
            PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(0x28), LPARAM(0)).unwrap();
            PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(0x0d), LPARAM(0)).unwrap();
        },
    )
    .unwrap();
    assert_eq!(prepared, Some(42));
    assert!(!unsafe { IsWindow(Some(root)).as_bool() });
    assert!(!unsafe { IsWindowVisible(owner.0).as_bool() });
    assert!(unsafe { GetCapture() }.is_invalid());

    let mut parent = tree().remove(0);
    parent.children = Some(tree());
    let mut updated = false;
    let foreground = unsafe { GetForegroundWindow() };
    let live_res = run_updated(
        owner.0,
        vec![parent],
        POINT { x: 30, y: 30 },
        foreground,
        (
            |_| Ok(foreground),
            |hwnd| unsafe {
                for key in [0x28, 0x27, 0x28, 0x0d, 0x1b] {
                    PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(key), LPARAM(0)).unwrap();
                }
            },
        ),
        |menu| {
            if menu.submenu_open(0) && !updated {
                let mut replacement = tree();
                replacement[0].command = 77;
                menu.replace_submenu(0, replacement)?;
                updated = true;
            }
            Ok(())
        },
        false,
        320,
    )
    .unwrap();
    assert!(updated);
    assert_eq!(live_res, Some(77));
    assert!(unsafe { GetCapture() }.is_invalid());
}
