//! Real HWND lifecycle/message tests; no system history, and not a substitute for manual-input acceptance.
use super::*;
struct Owner(HWND);
impl Owner {
    fn new() -> Self {
        Self(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("menu test"),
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
fn rows() -> Vec<Row> {
    vec![Row {
        key: 0,
        deletable: false,
        thumbnail: None,
        accent: None,
        label: "原生菜单测试(&T)\tCtrl+Shift+C".into(),
        enabled: true,
        checked: true,
        submenu: false,
        separator: false,
        focused: false,
        radio: true,
        default: true,
    }]
}
fn panel(owner: HWND) -> Panel {
    Panel::create(
        owner,
        RECT {
            left: 20,
            top: 20,
            right: 260,
            bottom: 80,
        },
        30,
        rows(),
    )
    .unwrap()
}

#[test]
fn menu_for_child_control_inherits_root_capture_exclusion_before_showing() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let owner = Owner::new();
        SetWindowDisplayAffinity(owner.0, WDA_EXCLUDEFROMCAPTURE).unwrap();
        let child = Owner(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("menu trigger"),
                WS_CHILD,
                0,
                0,
                20,
                20,
                Some(owner.0),
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let popup = panel(child.0);
        assert!(!IsWindowVisible(popup.hwnd).as_bool());
        let mut affinity = 0;
        GetWindowDisplayAffinity(popup.hwnd, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
    });
}

#[test]
fn notification_reentrancy_cannot_keep_a_destroyed_selection_valid() {
    let owner = Owner::new();
    let panel = panel(owner.0);
    assert!(panel.notification_guard(|| {}));
    assert!(!panel.notification_guard(|| unsafe {
        DestroyWindow(panel.hwnd).unwrap();
    }));
    assert!(!panel.notification_guard(|| panic!("destroyed panel must not notify")));
}

#[test]
fn notification_reentrancy_preserves_cancel_even_if_hwnd_and_capture_stay_unchanged() {
    let owner = Owner::new();
    let panel = panel(owner.0);
    assert!(!panel.notification_guard(|| unsafe {
        SendMessageW(panel.hwnd, WM_CANCELMODE, None, None);
    }));
    assert!(panel.alive());
    assert!(!panel.notification_guard(|| panic!("pending cancellation must not notify")));
}

#[test]
fn plain_labels_use_only_padding_and_checks_paint_on_the_right() {
    use crate::desktop::chrome_skin as skin;
    use neuro_mini_ui::theme::Preference;
    let owner = Owner::new();
    let p = panel(owner.0);
    let mut entries = rows();
    entries[0].label = "锁定".into();
    entries[0].checked = false;
    let plain = Panel::preferred_width(owner.0, &entries).unwrap();
    let dpi = p.data.dpi;
    let metrics = columns::Metrics::new(dpi, false, false, &entries[0]);
    let col = metrics.columns(
        RECT {
            right: plain,
            ..Default::default()
        },
        0,
    );
    assert_eq!(col.mark.left, col.mark.right);
    assert_eq!(col.label.left, font::scaled(10, dpi));
    assert_eq!(col.label.right, plain - col.label.left);
    entries[0].checked = true;
    assert_eq!(
        Panel::preferred_width(owner.0, &entries).unwrap() - plain,
        font::scaled(16, dpi)
    );
    p.show().unwrap();
    for pref in [Preference::Light, Preference::Dark] {
        skin::test_mode(pref);
        for radio in [true, false] {
            entries[0].radio = radio;
            let ink = skin::bgr(skin::accent());
            let found = std::rc::Rc::new(std::cell::Cell::new(false));
            let result = found.clone();
            PAINT_OBSERVER.with_borrow_mut(|slot| {
                *slot = Some(Box::new(move |dc, r| unsafe {
                    // Allow antialiasing; no label or shortcut reaches this strip.
                    let right = r.right - font::scaled(10, dpi);
                    result.set((right - font::scaled(16, dpi)..right).any(|x| {
                        (1..30).any(|y| {
                            let pixel = GetPixel(dc, x, y).0;
                            [0, 8, 16]
                                .into_iter()
                                .all(|s| ((pixel >> s) & 255u32).abs_diff((ink >> s) & 255u32) < 65)
                        })
                    }));
                }))
            });
            p.update(entries.clone()).unwrap();
            unsafe {
                let _ = InvalidateRect(Some(p.hwnd), None, false);
                let _ = UpdateWindow(p.hwnd);
            }
            PAINT_OBSERVER.with_borrow_mut(|slot| *slot = None);
            assert!(found.get(), "{pref:?} radio={radio}");
        }
    }
}
#[test]
fn menu_perimeter_survives_full_width_row_paint_in_both_themes() {
    use crate::desktop::chrome_skin as skin;
    use neuro_mini_ui::theme::Preference;
    let owner = Owner::new();
    let p = panel(owner.0);
    p.show().unwrap();
    for pref in [Preference::Light, Preference::Dark] {
        skin::test_mode(pref);
        let pixels = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let result = pixels.clone();
        PAINT_OBSERVER.with_borrow_mut(|slot| {
            *slot = Some(Box::new(move |dc, r| unsafe {
                *result.borrow_mut() = vec![
                    GetPixel(dc, 0, 1),
                    GetPixel(dc, r.right - 1, 1),
                    GetPixel(dc, 5, 0),
                    GetPixel(dc, 5, r.bottom - 1),
                ];
            }))
        });
        unsafe {
            let _ = InvalidateRect(Some(p.hwnd), None, false);
            let _ = UpdateWindow(p.hwnd);
        }
        PAINT_OBSERVER.with_borrow_mut(|slot| *slot = None);
        assert_eq!(*pixels.borrow(), [COLORREF(skin::bgr(skin::edge())); 4]);
    }
}
#[test]
fn real_panel_paints_routes_messages_and_destroys_before_data() {
    let owner = Owner::new();
    let panel = panel(owner.0);
    let hwnd = panel.hwnd;
    panel.show().unwrap();
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = UpdateWindow(hwnd);
        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x1b)), None);
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(LPARAM((12 << 16) | 10)));
    }
    assert!(panel.data.paints.get() > 0);
    assert_eq!(panel.next_event(), Some(Event::Key(0x1b)));
    assert_eq!(panel.next_event(), Some(Event::Down(10, 12)));
    panel.update(rows()).unwrap();
    drop(panel);
    assert!(!unsafe { IsWindow(Some(hwnd)).as_bool() });
}
#[test]
fn panel_is_a_system_pointer_target_outside_its_owner_without_activation() {
    crate::desktop::workspace_window_fixture::with_private_desktop(check_system_pointer_target);
}

fn check_system_pointer_target() {
    let owner = Owner::new();
    let panel = panel(owner.0);
    let point = POINT { x: 220, y: 40 };
    unsafe {
        let foreground = GetForegroundWindow();
        assert_eq!(
            SendMessageW(
                panel.hwnd,
                WM_NCHITTEST,
                None,
                Some(LPARAM(((point.y << 16) | point.x) as isize)),
            ),
            LRESULT(HTCLIENT as isize),
        );
        panel.show().unwrap();
        SetWindowPos(
            panel.hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .unwrap();
        assert_eq!(WindowFromPoint(point), panel.hwnd);
        assert_eq!(GetForegroundWindow(), foreground);
    }
}
#[test]
fn real_panel_paints_shared_thumbnail_on_normal_and_focused_background() {
    let owner = Owner::new();
    let panel = panel(owner.0);
    let image = crate::image_decode::Image {
        width: 2,
        height: 1,
        pixels: vec![10, 20, 30, 128, 0, 0, 0, 0].into(),
    };
    let thumbnail = crate::image_thumbnail::Thumbnail::from_image(&image).unwrap();
    panel.show().unwrap();
    for focused in [false, true] {
        let mut rows = rows();
        rows[0].thumbnail = Some(thumbnail.clone());
        rows[0].focused = focused;
        panel.update(rows).unwrap();
        unsafe {
            let _ = UpdateWindow(panel.hwnd);
        }
        assert!(!panel.data.failed.get());
    }
    assert!(panel.data.paints.get() >= 2);
}
#[test]
fn owner_destruction_and_input_overflow_fail_closed() {
    let owner = Owner::new();
    let panel = panel(owner.0);
    for _ in 0..65 {
        unsafe {
            SendMessageW(panel.hwnd, WM_KEYDOWN, Some(WPARAM(40)), None);
        }
    }
    assert_eq!(panel.next_event(), Some(Event::Cancel));
    drop(owner);
    assert!(!panel.alive());
    assert!(panel.update(rows()).is_err());
    drop(panel);
}

#[test]
fn destruction_supersedes_pending_input_and_motion_is_coalesced() {
    let owner = Owner::new();
    let panel = panel(owner.0);
    for y in 0..100 {
        unsafe {
            SendMessageW(panel.hwnd, WM_MOUSEMOVE, None, Some(LPARAM(y << 16)));
        }
    }
    assert_eq!(panel.next_event(), Some(Event::Move(0, 99)));
    assert!(panel.next_event().is_none());
    unsafe {
        SendMessageW(panel.hwnd, WM_KEYDOWN, Some(WPARAM(13)), None);
    }
    drop(owner);
    assert_eq!(panel.next_event(), Some(Event::Cancel));
}

#[test]
fn real_gdi_measurement_expands_long_labels_and_shortcut_columns() {
    let owner = Owner::new();
    let mut measured = rows();
    let short = Panel::preferred_width(owner.0, &measured).unwrap();
    for (case, label) in [
        (
            "label only",
            format!("{}\tCtrl+Shift+C", "长菜单标签".repeat(20)),
        ),
        (
            "shortcut only",
            "原生菜单测试(&T)\tCtrl+Shift+Alt+F12".into(),
        ),
    ] {
        measured[0].label = label;
        assert!(
            Panel::preferred_width(owner.0, &measured).unwrap() > short,
            "{case}"
        );
    }
    measured[0].label = "x".repeat(128 * 1024 + 1);
    assert!(Panel::preferred_width(owner.0, &measured).is_err());
}

#[test]
fn real_paint_reuses_shortcut_measurement_until_the_label_changes() {
    let owner = Owner::new();
    let panel = panel(owner.0);
    panel.show().unwrap();
    let cached_width = || unsafe {
        // Provide no usable DC: only successfully drawn/measured content may expose widths here.
        panel.data.rows.borrow_mut().shortcut_width(HDC::default())
    };
    unsafe { UpdateWindow(panel.hwnd).ok().unwrap() };
    let first = cached_width().expect("initial paint measured shortcuts");
    assert!(first > 0);
    let mut same = rows();
    same[0].focused = true;
    panel.update(same).unwrap();
    assert_eq!(cached_width(), Some(first));
    let mut changed = rows();
    changed[0].label = "原生菜单测试(&T)\tCtrl+Shift+Alt+F12".into();
    panel.update(changed).unwrap();
    assert_eq!(cached_width(), None);
    unsafe { UpdateWindow(panel.hwnd).ok().unwrap() };
    assert!(cached_width().unwrap() > first);
    assert!(!panel.data.failed.get());
}
