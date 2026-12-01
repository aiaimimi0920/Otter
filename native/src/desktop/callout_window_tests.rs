//! One native property click and a tip-to-box drag. Inspect the actual boxed
//! EDIT and compare restored output, including pixels outside the text box.
use super::*;
use crate::{
    desktop::{self, export, text_input},
    viewport::Point,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
#[test]
fn callout_button_drag_inline_commit_retains_tip_tail_wrap_and_history() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let hwnd = f.owner.0;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        f.state
            .canvas
            .borrow_mut()
            .replace_image(crate::image_decode::Image {
                width: 320,
                height: 200,
                pixels: [81, 91, 101, 255].repeat(320 * 200).into(),
            })
            .unwrap();
        desktop::context_menu::execute(hwnd, &f.state, 0x58).unwrap();
        refresh(&f.state);
        let button = property(&f, edit_properties::CALLOUT);
        SendMessageW(button, BM_CLICK, None, None);
        dispatch_property(&f);
        assert!(f.state.canvas.borrow().tool_profiles.callout);
        let dpi = GetDpiForWindow(hwnd) as f32;
        f.state.canvas.borrow_mut().viewport = crate::viewport::Viewport {
            origin: Point::default(),
            scale: 96. / dpi,
        };
        let p = |x: i32, y: i32| Some(LPARAM(((y << 16) | x) as isize));
        f.state.canvas.borrow_mut().software_renderer = true;
        let pixel = |x, y| {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            SendMessageW(hwnd, WM_PAINT, None, None);
            f.state
                .canvas
                .borrow()
                .ruler_strip(desktop::ruler_surface::Strip { x, y, w: 1, h: 1 })
                .unwrap()
                .pixels
                .to_vec()
        };
        let begin = || {
            let under = pixel(84, 36);
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(72, 36));
            assert!(f.state.inline_text.borrow().is_none());
            assert!(f.state.canvas.borrow().callout_drag.is_some());
            assert_ne!(pixel(84, 36), under, "box visible on first down");
            let under = pixel(60, 44);
            SendMessageW(hwnd, WM_MOUSEMOVE, None, p(48, 44));
            assert_ne!(pixel(60, 44), under, "live leader before release");
            SendMessageW(hwnd, WM_LBUTTONUP, None, p(12, 52));
            let edit = GetFocus();
            assert!(
                GetWindow(edit, GW_CHILD).is_ok(),
                "DirectWrite cover over real EDIT"
            );
            edit
        };
        begin();
        text_input::inline::finish(hwnd, &f.state, false).unwrap();
        assert!(f.state.canvas.borrow().editor.elements().is_empty());
        let edit = begin();
        let content = "Review 中文 text that wraps across multiple lines in a narrow balloon";
        SetWindowTextW(edit, &windows::core::HSTRING::from(content)).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        let mut c = f.state.canvas.borrow_mut();
        let s = &c.editor.elements()[0];
        let text = s.text.as_ref().unwrap();
        assert_eq!(text.content(), content);
        let tip = Point { x: 12., y: 52. };
        assert_eq!(text.callout(), Some(tip));
        assert!((s.points[0].x - 72.).abs() < 0.01);
        assert!(s.points[1].y - s.points[0].y > 35.);
        let baseline = |t: &crate::text_annotation::TextAnnotation| {
            desktop::annotation_text::measure_flip_metrics(t)
                .unwrap()
                .baseline_from_top
        };
        let bytes =
            crate::session_vector_write::encode(&c.editor, None, |t| Ok(baseline(t))).unwrap();
        let raw =
            serde_json::value::RawValue::from_string(String::from_utf8(bytes).unwrap()).unwrap();
        let restored = crate::session_vectors::restore_with_text(Some(&raw), |t| {
            Ok(crate::session_vectors::TextMetrics {
                size: desktop::annotation_text::measure(t).unwrap(),
                baseline: baseline(t),
            })
        })
        .unwrap();
        let render = |e: &crate::editor::Editor| {
            let bytes = export::style::Snapshot::default()
                .encoded_png(c.image.as_ref().unwrap(), e, 1.)
                .unwrap();
            export::decode_png(bytes.to_vec())
        };
        let orig = render(&c.editor);
        let replay = render(&restored.editor);
        assert_eq!(orig.pixels, replay.pixels);
        // Wrapped font metrics determine the body's center and hence the
        // attachment height. The tip-to-edge triangle is not horizontal.
        let [a, t, b] = s.callout_triangle().unwrap();
        let x = ((a.x + t.x + b.x) / 3.).floor() as usize;
        let y = ((a.y + t.y + b.y) / 3.).floor() as usize;
        assert!(x > 12 && x < 72 && y < orig.height as usize);
        let offset = (y * orig.width as usize + x) * 4;
        let crate::stroke_style::Color(red, green, blue) = s.fill.unwrap();
        assert_eq!(
            &orig.pixels[offset..offset + 4],
            &[blue, green, red, 255],
            "tail interior at {x},{y}"
        );
        let outside = ((y + 20) * orig.width as usize + x) * 4;
        assert_eq!(&orig.pixels[outside..outside + 4], &[81, 91, 101, 255]);
        assert!(c.editor.undo());
        assert!(c.editor.elements().is_empty());
        assert!(!c.editor.undo());
        assert!(c.editor.redo());
        assert_eq!(
            c.editor.elements()[0].text.as_ref().unwrap().callout(),
            Some(tip)
        );
        drop(c);
        for (target, release) in [(42, 92), (210, 235)] {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(release, 100));
            SendMessageW(hwnd, WM_LBUTTONUP, None, p(target, 100));
            SetWindowTextW(GetFocus(), windows::core::w!("Note")).unwrap();
            text_input::inline::finish(hwnd, &f.state, true).unwrap();
            let canvas = f.state.canvas.borrow();
            let stroke = canvas.editor.elements().last().unwrap();
            let [a, t, b] = stroke.callout_triangle().expect("an exposed leader");
            assert_eq!(
                t,
                Point {
                    x: target as f32,
                    y: 100.
                }
            );
            let x = ((a.x + t.x + b.x) / 3.).floor() as usize;
            let y = ((a.y + t.y + b.y) / 3.).floor() as usize;
            let png = export::style::Snapshot::default()
                .encoded_png(canvas.image.as_ref().unwrap(), &canvas.editor, 1.)
                .unwrap();
            let out = export::decode_png(png.to_vec());
            let offset = (y * out.width as usize + x) * 4;
            let crate::stroke_style::Color(r, g, b) = stroke.fill.unwrap();
            assert_eq!(
                &out.pixels[offset..offset + 4],
                &[b, g, r, 255],
                "target {target}"
            );
        }
        // A single curved gesture must keep the actual intermediate waypoint,
        // not substitute a curve inferred from the box and tip.
        f.state.canvas.borrow_mut().selected = None;
        refresh(&f.state);
        let jitter = || {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(130, 140));
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(132, 141));
            SendMessageW(hwnd, WM_LBUTTONUP, None, p(131, 140));
            SetWindowTextW(GetFocus(), windows::core::w!("Plain")).unwrap();
            text_input::inline::finish(hwnd, &f.state, true).unwrap();
            let c = f.state.canvas.borrow();
            let t = c.editor.elements().last().unwrap().text.as_ref().unwrap();
            assert_eq!(t.content(), "Plain");
            assert!(t.callout().is_none() && t.curve().is_empty());
        };
        jitter();
        f.state.canvas.borrow_mut().selected = None;
        refresh(&f.state);
        SendMessageW(property(&f, edit_properties::CURVE), BM_CLICK, None, None);
        dispatch_property(&f);
        assert!(f.state.canvas.borrow().tool_profiles.curved_callout);
        jitter();
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(130, 100));
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(80, 22));
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(50, 22));
        let preview_pixel = pixel(65, 22);
        assert_ne!(&preview_pixel, &[81, 91, 101, 255]);
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(131, 100));
        SetWindowTextW(GetFocus(), windows::core::w!("Curve")).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        {
            let c = f.state.canvas.borrow();
            let bytes =
                crate::session_vector_write::encode(&c.editor, None, |t| Ok(baseline(t))).unwrap();
            let raw = serde_json::value::RawValue::from_string(String::from_utf8(bytes).unwrap())
                .unwrap();
            let restored = crate::session_vectors::restore_with_text(Some(&raw), |t| {
                Ok(crate::session_vectors::TextMetrics {
                    size: desktop::annotation_text::measure(t).unwrap(),
                    baseline: baseline(t),
                })
            })
            .unwrap();
            assert_eq!(
                restored
                    .editor
                    .elements()
                    .last()
                    .unwrap()
                    .text
                    .as_ref()
                    .unwrap()
                    .curve(),
                &[Point { x: 80., y: 22. }, Point { x: 50., y: 22. }]
            );
            let png = export::style::Snapshot::default()
                .encoded_png(c.image.as_ref().unwrap(), &restored.editor, 1.)
                .unwrap();
            let image = export::decode_png(png.to_vec());
            let offset = (22 * image.width as usize + 65) * 4;
            assert_eq!(&image.pixels[offset..offset + 4], &preview_pixel);
        }
        // Dragging past the image edge clamps the tip cleanly instead of discarding the callout.
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(40, 40));
        SendMessageW(
            hwnd,
            WM_MOUSEMOVE,
            Some(WPARAM(1)),
            Some(LPARAM(
                ((-12i16 as u16 as isize) << 16) | (-18i16 as u16 as isize),
            )),
        );
        SendMessageW(
            hwnd,
            WM_LBUTTONUP,
            None,
            Some(LPARAM(
                ((-12i16 as u16 as isize) << 16) | (-18i16 as u16 as isize),
            )),
        );
        SetWindowTextW(GetFocus(), windows::core::w!("Edge")).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        assert_eq!(
            f.state
                .canvas
                .borrow()
                .editor
                .elements()
                .last()
                .unwrap()
                .text
                .as_ref()
                .unwrap()
                .callout(),
            Some(Point { x: 0., y: 0. })
        );
        // Crossing the box interior with >128 dense samples and folding back preserves the outer apex without an interior crossover spike.
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(80, 120));
        for x in (82..=250).step_by(2) {
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(x, 122));
        }
        for step in 1..=60 {
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(250 - step, 122));
        }
        let apex_pixel = pixel(250, 122);
        assert_ne!(&apex_pixel, &[81, 91, 101, 255]);
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(188, 122));
        // The last two-pixel step points left. Its two wings must extend
        // behind the tip, not vanish into the horizontal shaft.
        let wings = [(194, 119), (194, 125)].map(|(x, y)| pixel(x, y));
        assert!(wings.iter().all(|px| px.as_slice() != [81, 91, 101, 255]));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(188, 122));
        SetWindowTextW(GetFocus(), windows::core::w!("Dense")).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        let c = f.state.canvas.borrow();
        let dense = c.editor.elements().last().unwrap().text.as_ref().unwrap();
        assert_eq!(dense.callout(), Some(Point { x: 188., y: 122. }));
        assert_eq!(dense.curve().len(), 128);
        assert!(dense.curve().iter().any(|pt| pt.x >= 248.));
        let png = export::style::Snapshot::default()
            .encoded_png(c.image.as_ref().unwrap(), &c.editor, 1.)
            .unwrap();
        let out = export::decode_png(png.to_vec());
        let off = (122 * out.width as usize + 250) * 4;
        assert_eq!(&out.pixels[off..off + 4], &apex_pixel);
        for (y, expected) in [119, 125].into_iter().zip(wings) {
            let off = (y * out.width as usize + 194) * 4;
            assert_eq!(&out.pixels[off..off + 4], expected);
        }
    });
}
