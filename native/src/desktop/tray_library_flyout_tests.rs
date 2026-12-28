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
fn favorite_theme_repaints_in_place_without_losing_filtered_selection_or_thumbnails() {
    use crate::desktop::{modal_bitmap_fixture, strip_theme, workspace_window_fixture};
    use neuro_mini_ui::theme::{Graphite, Preference};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, GetFocus};

    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = modal_bitmap_fixture::access_language();
        let _session = desktop::buffered_paint::Session::new().unwrap();
        let input = || (GetForegroundWindow(), GetFocus(), GetCapture());
        let before = input();
        let anchor = RECT {
            left: 40,
            top: 40,
            right: 240,
            bottom: 68,
        };
        let win = Window::new(anchor, 2, Default::default()).unwrap();
        let h = win.handle();
        let bounds = || {
            let mut rc = RECT::default();
            GetWindowRect(h, &mut rc).unwrap();
            rc
        };
        let original = bounds();
        {
            let mut m = win.model.borrow_mut();
            for i in 0..31 {
                let label = if i == 0 {
                    "Hidden".to_owned()
                } else {
                    format!("Study {i:02}")
                };
                m.entries.push(index::Entry {
                    id: format!("entry-{i}"),
                    source_unit: String::new(),
                    keywords: otter_core::library_search_filter::IndexText::favorite(
                        &label, "", "", "",
                    ),
                    label,
                });
                let rgba = [50 + i as u8 * 4, 101, 152, 255];
                m.thumbs
                    .push((i, Thumbnail::from_rgba(2, 1, &rgba.repeat(2)).unwrap()));
            }
            for ch in "Study".encode_utf16() {
                m.input(WM_CHAR, ch as usize, POINT::default(), false);
            }
            m.apply_wheel(-120);
            m.selected = vec![5, 4];
            m.hot = Some(Hit::Card(6));
        }
        win.redraw();
        for (mode, theme, suffix) in [
            (Preference::Light, Graphite::Light, "light"),
            (Preference::Dark, Graphite::Dark, "dark"),
        ] {
            let _ = UpdateWindow(h);
            assert!(!GetUpdateRect(h, None, false).as_bool());
            strip_theme::publish(mode);
            assert!(
                GetUpdateRect(h, None, false).as_bool(),
                "{suffix}: missing invalidation"
            );
            let _ = UpdateWindow(h);
            assert_eq!(desktop::modal_shell::theme(h), Some(theme));
            assert_eq!(bounds(), original);
            assert_eq!(input(), before);
            let mut affinity = 99;
            GetWindowDisplayAffinity(h, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_NONE.0);
            let m = win.model.borrow();
            assert!(m.focus && m.query == "Study");
            assert_eq!((m.scroll, m.hot), (75, Some(Hit::Card(6))));
            assert_eq!(m.slots, (1..31).collect::<Vec<_>>());
            let ids: Vec<_> = m
                .selected
                .iter()
                .map(|&i| m.entries[i].id.as_str())
                .collect();
            assert_eq!(ids, ["entry-5", "entry-4"]);
            check_favorite_paint(&m, theme, suffix);
        }
        assert_eq!(
            win.model
                .borrow_mut()
                .input(WM_KEYDOWN, 13, POINT::default(), false),
            Some(Hit::Paste)
        );
        drop(win);
        assert!(!strip_theme::modeless::tracks(h));
        assert!(!IsWindow(Some(h)).as_bool());
    });
}

// Render the same snapshot as WM_PAINT to an owned DIB. Never sample an on-screen tray or document.
unsafe fn check_favorite_paint(m: &Model, theme: neuro_mini_ui::theme::Graphite, suffix: &str) {
    let size = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
        width: m.px(356) as u32,
        height: m.px(390) as u32,
    };
    let dib = crate::software_dib::Bitmap::new(size).unwrap();
    paint::paint(dib.dc(), m);
    GdiFlush().ok().unwrap();
    let pixels = dib.pixels();
    let pixel = |x: i32, y: i32| {
        let [b, g, r, _] = pixels[(y as u32 * size.width + x as u32) as usize];
        u32::from_be_bytes([0, r, g, b])
    };
    let c = theme.colors();
    assert_eq!(pixel(m.px(4), m.px(20)), c.panel, "{suffix} shell");
    assert_eq!(pixel(m.px(230), m.px(20)), c.background, "{suffix} search");
    assert_eq!(pixel(m.px(4), m.px(370)), c.background, "{suffix} footer");
    let (_, card) = m.grid().find(|(hit, _)| *hit == Hit::Card(4)).unwrap();
    let y = card.top + m.px(38);
    assert_eq!(pixel(card.left, y), c.accent, "{suffix} selected edge");
    assert_eq!(
        pixel(card.left + m.px(55), y),
        0x426598,
        "{suffix} thumbnail"
    );
    let bar = m.scrollbar().unwrap().thumb;
    assert_eq!(
        pixel((bar.left + bar.right) / 2, (bar.top + bar.bottom) / 2),
        c.scroll
    );
    desktop::strip_theme::samples::save_pixels(&format!("tray-favorites-{suffix}"), size, &pixels);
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
