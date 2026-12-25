//! Test the HWND handoff, split buttons and the actual staged PNG, not a second mock layout.
use super::*;

#[test]
fn tutorial_review_raises_and_restores_without_permanent_topmost() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let (_window, hwnd, _) = fixture(1);
        let visible = || {
            assert!(IsWindowVisible(hwnd).as_bool());
            assert!(!IsIconic(hwnd).as_bool());
            assert_eq!(
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize,
                0
            );
            assert_eq!(GetActiveWindow(), hwnd);
        };
        visible();
        let _ = ShowWindow(hwnd, SW_MINIMIZE);
        assert!(IsIconic(hwnd).as_bool());
        assert!(activate());
        visible();
        let _ = ShowWindow(hwnd, SW_HIDE);
        assert!(activate());
        visible();
    });
}

#[test]
fn tutorial_expand_scroll_back_and_save_the_same_png_pixels() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let (_window, hwnd, dir) = fixture(4);
        settle(hwnd);
        let layout = read(|s| s.layout).unwrap();
        let edits = read(|s| s.edits).unwrap();
        let position = || read(|s| s.reader.as_ref().unwrap().position()).unwrap();
        for (preview, output, name) in [
            (
                Action::PreviewInline,
                Action::ExportInlinePng,
                "sop-reader-inline",
            ),
            (
                Action::PreviewGuide,
                Action::ExportLongPng,
                "sop-reader-guide",
            ),
        ] {
            let rect = |a| layout.buttons().find(|(b, _)| *b == a).unwrap().1;
            assert!(rect(preview).left > rect(output).right);
            SetWindowTextW(edits[1], &HSTRING::from(name)).unwrap();
            button(hwnd, preview);
            settle(hwnd);
            assert_eq!(read(|s| s.history.exported), Some(false));
            assert!(edits.iter().all(|&e| !IsWindowVisible(e).as_bool()));
            assert_eq!(position(), (false, 0.));
            print_with_surface(hwnd, name, 0x090c11);
            SendMessageW(
                hwnd,
                WM_MOUSEWHEEL,
                Some(WPARAM(((-120i16) as u16 as usize) << 16)),
                None,
            );
            assert!(position().1 > 0.);
            let click = |x| {
                for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                    press(hwnd, msg, (x, 24.));
                }
            };
            click(layout.w - 200.);
            assert!(position().0);
            click(layout.w - 200.);
            assert!(!position().0 && position().1 > 0.);
            let esc = MSG {
                hwnd,
                message: WM_KEYDOWN,
                wParam: WPARAM(VK_ESCAPE.0 as usize),
                ..Default::default()
            };
            assert!(translate(&esc));
            assert!(read(|s| s.reader.is_none() && !s.history.exported).unwrap());
            assert!(edits.iter().all(|&e| IsWindowVisible(e).as_bool()));
            assert_eq!(fields::get(edits[1]), name);
            button(hwnd, preview);
            settle(hwnd);
            let frozen = read(|s| {
                let proof = s.reader.as_ref().unwrap();
                assert_eq!(proof.action, output);
                proof.image.clone()
            })
            .unwrap();
            let path = dir.join(format!("{name}.png"));
            assert!(!path.exists());
            let dest = if output == Action::ExportLongPng {
                export::Destination::Png(path.clone())
            } else {
                export::Destination::Inline(path.clone())
            };
            jobs::publish(hwnd, dest);
            settle(hwnd);
            assert!(read(|s| s.reader.is_none() && s.history.exported).unwrap());
            let saved =
                crate::capture_history::originals::decode_png(&fs::read(path).unwrap()).unwrap();
            assert_eq!((saved.width, saved.height), (frozen.width, frozen.height));
            assert!(saved.pixels[..] == frozen.pixels[..]);
        }
        button(hwnd, Action::PreviewInline);
        jobs::cancel(hwnd);
        settle(hwnd);
        assert!(read(|s| s.reader.is_none() && s.status == Some("sop-review-cancelled")).unwrap());
    });
}
