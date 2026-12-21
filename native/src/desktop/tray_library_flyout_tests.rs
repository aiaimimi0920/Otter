use super::*;
#[test]
fn search_and_click_share_scaled_grid_and_ordered_selection() {
    let mut m = Model::default();
    m.lib = 2;
    m.dpi = 144;
    for i in 0..30 {
        let name = format!("item {i} 🐾");
        m.entries.push(index::Entry {
            id: i.to_string(),
            source_unit: String::new(),
            keywords: otter_core::library_search_filter::IndexText::favorite(&name, "", "", ""),
            label: name,
        });
    }
    m.filter();
    let mut click = |x, flags| {
        let p = POINT {
            x: m.px(x),
            y: m.px(90),
        };
        m.input(WM_LBUTTONDOWN, flags, p, false);
        m.input(WM_LBUTTONUP, flags, p, false)
    };
    assert_eq!(click(145, 8), None);
    assert_eq!(click(45, 4), None);
    assert_eq!(m.selected, [1, 0]);
    assert_eq!(
        m.input(WM_KEYDOWN, 13, POINT::default(), false),
        Some(Hit::Paste)
    );
    for c in "item 28".encode_utf16() {
        m.input(WM_CHAR, c as _, POINT::default(), false);
    }
    assert_eq!(m.slots, [28]);
    assert!(m.selected.is_empty());
    m.input(WM_KEYDOWN, 65, POINT::default(), true);
    for c in "🐾".encode_utf16() {
        m.input(WM_CHAR, c as _, POINT::default(), false);
    }
    assert_eq!(m.query, "🐾");
    assert_eq!(m.slots.len(), 30);
    m.input(WM_KEYDOWN, 8, POINT::default(), false);
    assert!(m.query.is_empty());
    let p = POINT {
        x: m.px(110),
        y: m.px(60),
    };
    m.input(WM_LBUTTONDOWN, 0, p, false);
    assert_eq!(m.input(WM_LBUTTONUP, 0, POINT::default(), false), None);
    m.input(WM_LBUTTONDOWN, 0, p, false);
    assert_eq!(m.input(WM_LBUTTONUP, 0, p, false), Some(Hit::Delete(0)));
    m.input(WM_MOUSEWHEEL, ((-120i16) as u16 as usize) << 16, p, false);
    assert!(m.scroll > 0);
}
#[test]
fn panel_flips_flush_and_clamps_to_work_area() {
    let work = RECT {
        left: -1200,
        right: 0,
        top: 20,
        bottom: 800,
    };
    let a = RECT {
        left: -350,
        right: -40,
        top: 680,
        bottom: 790,
    };
    let b = window::place(a, work, 356, 390);
    assert_eq!((b.right, b.bottom), (a.left, 800));
    let a = RECT {
        left: -1050,
        right: -750,
        top: 0,
        ..a
    };
    let b = window::place(a, work, 356, 390);
    assert_eq!((b.left, b.top), (a.right, 20));
}
#[test]
fn flyout_hwnd_neither_takes_focus_nor_capture() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetCapture;
        let _session = desktop::buffered_paint::Session::new().unwrap();
        let before = (GetForegroundWindow(), GetCapture());
        let win = Window::new(
            RECT {
                left: 100,
                top: 100,
                right: 400,
                bottom: 400,
            },
            0,
            Default::default(),
        )
        .unwrap();
        assert_eq!((GetForegroundWindow(), GetCapture()), before);
        assert!(win.bounds.right > win.bounds.left);
        let mut affinity = 99;
        GetWindowDisplayAffinity(win.handle(), &mut affinity).unwrap();
        assert_eq!(affinity, WDA_NONE.0);
        let hit = SendMessageW(
            win.handle(),
            WM_NCHITTEST,
            Some(WPARAM(0)),
            Some(LPARAM(
                ((win.bounds.top + 80) << 16 | (win.bounds.left + 80) & 0xffff) as isize,
            )),
        );
        assert_eq!(hit.0, HTCLIENT as isize);
        SendMessageW(
            win.handle(),
            WM_MOUSEWHEEL,
            Some(WPARAM(((-120i16 as u16 as usize) << 16) as _)),
            Some(LPARAM(0)),
        );
        assert_eq!(win.model.borrow().queued_wheel, -120);

        // Switching across History / Recent / Favorites reuses the exact same HWND without flicker.
        let mut win = win;
        let original_hwnd = win.handle();
        let model = std::rc::Rc::downgrade(&win.model);
        let expected_dpi = win.model.borrow().dpi;
        for (lib, top) in [(1, 128), (2, 156), (0, 100)] {
            win.retarget(
                RECT {
                    left: 100,
                    top,
                    right: 400,
                    bottom: top + 28,
                },
                lib,
                Default::default(),
            )
            .unwrap();
            assert_eq!(win.handle(), original_hwnd);
            assert_eq!(win.lib, lib);
            assert_eq!(win.model.borrow().lib, lib);
            assert!(win.model.borrow().query.is_empty());
            win.model.borrow_mut().query = "keep".into();
            let mut moved = win.anchor;
            moved.top += 1;
            win.model.borrow_mut().dpi = expected_dpi + 24;
            win.retarget(moved, lib, Default::default()).unwrap();
            assert_eq!(win.model.borrow().dpi, expected_dpi);
            win.redraw();
            let _ = UpdateWindow(original_hwnd);
            assert_eq!(win.model.borrow().query, "keep");
            assert_eq!(win.handle(), original_hwnd);
        }
        drop(win);
        assert!(!IsWindow(Some(original_hwnd)).as_bool());
        assert!(model.upgrade().is_none());
    });
}

#[test]
fn scrollbar_track_click_thumb_drag_and_parent_wheel_scroll_flyout() {
    let mut m = Model::default();
    m.lib = 2;
    m.dpi = 144;
    for i in 0..30 {
        let name = format!("entry {i}");
        m.entries.push(index::Entry {
            id: i.to_string(),
            source_unit: String::new(),
            keywords: otter_core::library_search_filter::IndexText::favorite(&name, "", "", ""),
            label: name,
        });
    }
    m.filter();
    let sb = m.scrollbar().expect("30 entries must show scrollbar");
    let x = (sb.hit_track.left + sb.hit_track.right) / 2;

    // Track click below thumb pages down without invoking any card.
    assert_eq!(
        m.input(
            WM_LBUTTONDOWN,
            0,
            POINT {
                x,
                y: sb.hit_track.bottom - 4
            },
            false
        ),
        None
    );
    assert_eq!(
        m.input(
            WM_LBUTTONUP,
            0,
            POINT {
                x,
                y: sb.hit_track.bottom - 4
            },
            false
        ),
        None
    );
    assert!(m.scroll > 0 && m.scroll < sb.max_scroll);

    // Track click above thumb pages back up to top.
    let sb = m.scrollbar().unwrap();
    m.input(
        WM_LBUTTONDOWN,
        0,
        POINT {
            x,
            y: sb.hit_track.top + 2,
        },
        false,
    );
    m.input(
        WM_LBUTTONUP,
        0,
        POINT {
            x,
            y: sb.hit_track.top + 2,
        },
        false,
    );
    assert_eq!(m.scroll, 0);

    // Pressing thumb and dragging (even when cursor drifts outside x < 0) scrolls smoothly to max.
    let sb = m.scrollbar().unwrap();
    let thumb_mid = (sb.thumb.top + sb.thumb.bottom) / 2;
    assert_eq!(
        m.input(WM_LBUTTONDOWN, 0, POINT { x, y: thumb_mid }, false),
        None
    );
    assert!(m.scroll_drag.is_some());
    assert_eq!(
        m.input(
            WM_MOUSEMOVE,
            1,
            POINT {
                x: -80,
                y: thumb_mid + sb.travel_px + 20
            },
            false
        ),
        None
    );
    assert_eq!(m.scroll, sb.max_scroll);
    assert_eq!(m.hot, None);
    assert_eq!(
        m.input(
            WM_LBUTTONUP,
            0,
            POINT {
                x: -80,
                y: thumb_mid + sb.travel_px
            },
            false
        ),
        None
    );
    assert!(m.scroll_drag.is_none());

    // Wheel routed while cursor is still on parent menu row (x < 0) scrolls the open flyout.
    m.input(
        WM_MOUSEWHEEL,
        ((120i16 as u16 as usize) << 16) as _,
        POINT {
            x: -24,
            y: m.px(80),
        },
        false,
    );
    assert!(m.scroll < sb.max_scroll);
}
