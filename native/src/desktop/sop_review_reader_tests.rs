//! Test the HWND handoff, split buttons and the actual staged PNG, not a second mock layout.
use super::*;

/// Change only the presentation of this live editor or proof, including its native EDIT children.
pub(super) unsafe fn theme_pair(hwnd: HWND, name: &str) {
    use crate::desktop::{modal_bitmap_fixture, modal_shell, strip_theme};
    use neuro_mini_ui::theme::{Graphite, Preference};
    let edits = read(|s| s.edits).unwrap();
    let values = edits.map(|e| fields::get(e));
    let focus = GetFocus();
    let view = || {
        read(|s| {
            (
                s.selected,
                s.scroll,
                s.stage_image(),
                s.reader.as_ref().map(|v| v.position()),
            )
        })
        .unwrap()
    };
    let before = view();
    let image = || {
        read(|s| {
            s.reader
                .as_ref()
                .map(|v| &v.image)
                .or_else(|| s.preview.current())
                .map(|v| v.pixels.clone())
        })
        .unwrap()
    };
    let pixels = image();
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds).unwrap();
    for (mode, theme, suffix) in [
        (Preference::Light, Graphite::Light, "light"),
        (Preference::Dark, Graphite::Dark, "dark"),
    ] {
        strip_theme::publish(mode);
        let (r, rgb) = modal_bitmap_fixture::client_rgb(hwnd);
        assert_eq!(bounds, r);
        let sample = |x, y| {
            let offset = ((y * r.right + x) * 3) as usize;
            &rgb[offset..offset + 3]
        };
        let c = theme.colors();
        assert_eq!(
            sample(5, 4),
            &c.panel.to_be_bytes()[1..],
            "{name}-{suffix} header"
        );
        assert_eq!(modal_shell::theme(hwnd), Some(theme));
        assert_eq!(read(|s| s.edits), Some(edits));
        assert_eq!(edits.map(|e| fields::get(e)), values);
        assert_eq!(GetFocus(), focus);
        assert_eq!(view(), before);
        let l = read(|s| s.layout).unwrap();
        let px = |dip: f32| (dip * l.dpi / 96.).round() as i32;
        if let Some(p) = read(|s| s.press.filter(|p| s.mask && p.hit == Hit::Stage)).flatten() {
            let x = px((p.start.0 + p.end.0) * 0.5);
            let y = px((p.start.1 + p.end.1) * 0.5);
            assert_eq!(sample(x, y), [9, 12, 17], "{name}-{suffix}: draft mask");
        }
        if read(|s| s.doc.steps.is_empty()).unwrap() {
            let x = px(l.status.left + 3.);
            let y = px((l.status.top + l.status.bottom) * 0.5);
            assert_eq!(
                sample(x, y),
                &c.panel.to_be_bytes()[1..],
                "duplicate empty hint"
            );
        }
        if let Some(src) = &pixels {
            assert!(image().unwrap().same_storage(src));
        }
        for edit in edits {
            assert_eq!(IsWindowVisible(edit).as_bool(), before.3.is_none());
            if before.3.is_none() {
                let mut rect = RECT::default();
                GetWindowRect(edit, &mut rect).unwrap();
                let mut point = POINT {
                    x: rect.right - 3,
                    y: rect.top + 2,
                };
                assert!(ScreenToClient(hwnd, &mut point).as_bool());
                assert_eq!(
                    sample(point.x, point.y),
                    &c.field.to_be_bytes()[1..],
                    "{name}-{suffix} EDIT"
                );
            }
        }
        if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
            modal_bitmap_fixture::save(&dir, &format!("{name}-{suffix}"), c.background, r, &rgb);
        }
    }
}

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
            theme_pair(hwnd, name);
            SendMessageW(
                hwnd,
                WM_MOUSEWHEEL,
                Some(WPARAM(((-120i16) as u16 as usize) << 16)),
                None,
            );
            assert!(position().1 > 0.);
            let scrolled = position();
            crate::desktop::strip_theme::publish(neuro_mini_ui::theme::Preference::Light);
            assert_eq!(position(), scrolled);
            crate::desktop::strip_theme::publish(neuro_mini_ui::theme::Preference::Dark);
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
