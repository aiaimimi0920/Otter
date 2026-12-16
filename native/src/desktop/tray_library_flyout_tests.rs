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
    });
}
