//! Synthetic unequal pins. Inspect only the comparison drawn into our own bitmap.
use super::*;
unsafe fn add(app: &mut Application, small: bool) -> UnitId {
    let (w, h) = if small { (3, 3) } else { (10, 8) };
    let mut pixels = Vec::new();
    for y in 0..h {
        for x in 0..w {
            pixels.extend(if small || (3..6).contains(&x) && (2..5).contains(&y) {
                [255, 0, 0, 255]
            } else {
                [255; 4]
            });
        }
    }
    let image = crate::desktop::image::Image {
        width: w,
        height: h,
        pixels: pixels.into(),
    };
    let d = app
        .prepare_window_at(
            State::new(Some(image), true).unwrap(),
            false,
            PinRect {
                x: 100 + 100 * i32::from(small),
                y: 50,
                width: 60,
                height: 60,
            },
        )
        .unwrap();
    let id = d.state.unit_id.clone();
    app.workspace.add_units([id.clone()]).unwrap();
    d.show_content(SW_SHOWNOACTIVATE);
    app.documents.push(d);
    id
}
pub(super) unsafe fn samples(win: &Window, points: &[(i32, i32)]) -> Vec<COLORREF> {
    let dc = CreateCompatibleDC(None);
    let image = CreateBitmap(100, 80, 1, 32, None);
    assert!(!dc.is_invalid() && !image.is_invalid());
    let old = SelectObject(dc, image.into());
    win.route.view.borrow().as_ref().unwrap().paint(
        dc,
        RECT {
            left: 0,
            top: 0,
            right: 100,
            bottom: 80,
        },
    );
    let result = points.iter().map(|&(x, y)| GetPixel(dc, x, y)).collect();
    SelectObject(dc, old);
    let _ = DeleteObject(image.into());
    let _ = DeleteDC(dc);
    result
}
#[test]
fn unequal_flat_frames_align_for_wipe_and_blink_without_computing_differences() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let mut app = super::super::super::super::tests::pins();
        let a = add(&mut app, false);
        let b = add(&mut app, true);
        app.sync_workspace_chrome(true);
        for id in [&a, &b] {
            let h = document(&app, id).unwrap().window.0;
            app.chrome.select_for_test(h);
        }
        let presentation = Window::open([
            stitch::Source::capture(&document(&app, &a).unwrap().state).unwrap(),
            stitch::Source::capture(&document(&app, &b).unwrap().state).unwrap(),
        ])
        .unwrap();
        let win = &presentation;
        ready(win);
        let hwnd = win.route.hwnd.get().unwrap();
        let send = |msg, w, l| {
            SendMessageW(hwnd, msg, Some(WPARAM(w)), Some(LPARAM(l)));
        };
        let key = |c: u8| send(WM_KEYDOWN, c as usize, 0);
        let blue = COLORREF(0xff0000);
        let black = COLORREF(0);
        let first_small = win
            .route
            .view
            .borrow()
            .as_ref()
            .unwrap()
            .frames
            .as_ref()
            .unwrap()[0]
            .width
            == 3;
        let small_blink = || {
            key(b' ');
            if !first_small {
                send(WM_KEYUP, 0x20, 0);
            }
        };
        small_blink();
        assert_eq!(samples(win, &[(5, 5), (35, 25)]), [blue, black]);
        key(b'A');
        send(WM_KEYDOWN, b'A' as usize, 1 << 30); // auto-repeat must not toggle back
        assert_eq!(
            samples(win, &[(5, 5), (35, 25), (55, 45), (65, 45)]),
            [black, blue, blue, black]
        );
        key(b'V');
        let edge = if first_small { (5, 5) } else { (95, 75) };
        assert_eq!(
            samples(win, &[edge, (35, 25), (55, 45)]),
            [black, blue, blue]
        );
        let s = win.route.view.borrow();
        let v = s.as_ref().unwrap();
        assert!(v.title().contains(crate::ui_text::text("compare-center")));
        drop(s);
        key(b'A');
        assert!(win
            .route
            .view
            .borrow()
            .as_ref()
            .unwrap()
            .title()
            .contains(crate::ui_text::text("compare-top-left")));
        send(WM_CLOSE, 0, 0);
        assert!(win.route.hwnd.get().is_none());
        app.shutdown();
    });
}
