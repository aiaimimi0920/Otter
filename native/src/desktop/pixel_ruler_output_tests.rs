//! Decode actual PNG and Art input objects; no files outside the opt-in evidence directory.
use super::*;
use crate::desktop::{self as d, export};
use otter_core::pixel_rulers::{Kind, Mark, Visibility};
#[test]
fn rulers_are_opt_in_in_png_and_real_art_input_and_never_in_plain_snapshot() {
    let _apt = d::Apartment::new().unwrap();
    let mut c = d::edit_properties::redaction_output_tests::fixture_sized(true, 320, 240);
    c.ruler.list.bind(&c.editor);
    c.ruler.list.marks.push(Mark {
        kind: Kind::Line,
        points: [[40., 50.], [180., 50.], [0., 0.]],
        em: 12.,
        bounds: [0., 0., 320., 240.],
    });
    c.ruler.list.marks_changed();
    let unit = UnitId::parse("ruler-input").unwrap();
    let baseline = export::decode_png(
        export::style::Snapshot::default()
            .encoded_png(c.image.as_ref().unwrap(), &c.editor, 1.)
            .unwrap()
            .to_vec(),
    );
    let original_elements = c.editor.elements().len();
    for mode in [
        Visibility::Measuring,
        Visibility::Always,
        Visibility::Export,
    ] {
        c.ruler.list.set_visibility(mode);
        let (image, editor) = d::display_snapshot::output(&c, None).unwrap();
        let png = export::style::Snapshot::default()
            .encoded_png(&image, &editor, 1.)
            .unwrap();
        let decoded = export::decode_png(png.to_vec());
        let source = Source::capture_canvas("image".into(), unit.clone(), &c).unwrap();
        let batch = prepare(
            unit.clone(),
            c.editor.document_stamp(),
            vec![source],
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(batch.resources.len(), 1);
        let input = export::decode_png(batch.resources[0].image.png().to_vec());
        assert_eq!(
            &*input.pixels, &*decoded.pixels,
            "Art and PNG must share the exact ruler recipe"
        );
        assert_eq!(decoded.width, 320);
        assert_eq!(decoded.height, 240);
        let at = |x: usize, y: usize| &decoded.pixels[(y * 320 + x) * 4..(y * 320 + x + 1) * 4];
        assert_eq!(
            at(20, 20),
            [64, 64, 64, 255],
            "opaque redaction stays overwritten"
        );
        if mode == Visibility::Export {
            assert_ne!(&*decoded.pixels, &*baseline.pixels);
            assert_ne!(
                at(90, 50),
                [31, 77, 95, 255],
                "line is physically in exported pixels"
            );
            if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                use std::io::Write;
                let dir = std::path::Path::new(&dir);
                std::fs::File::create_new(dir.join("rulers-export.png"))
                    .unwrap()
                    .write_all(&png)
                    .unwrap();
                std::fs::File::create_new(dir.join("rulers-art-input.png"))
                    .unwrap()
                    .write_all(&batch.resources[0].image.png())
                    .unwrap();
            }
        } else {
            assert_eq!(&*decoded.pixels, &*baseline.pixels);
        }
        let (_, plain) = d::display_snapshot::capture(&c, None).unwrap();
        assert_eq!(
            plain.elements().len(),
            original_elements,
            "clipboard/AI snapshots remain ruler-free"
        );
    }
    assert_eq!(c.editor.elements().len(), original_elements);
}
#[test]
fn ruler_art_stamp_rejects_replaced_document_and_changed_export_permission() {
    let _apt = d::Apartment::new().unwrap();
    let state = d::State::new(
        Some(crate::image_decode::Image {
            width: 8,
            height: 8,
            pixels: [17, 33, 49, 255].repeat(64).into(),
        }),
        true,
    )
    .unwrap();
    let source = Source::capture_canvas(
        "image".into(),
        state.unit_id.clone(),
        &state.canvas.borrow(),
    )
    .unwrap();
    assert!(source.stamp.matches_state(&state));
    state
        .canvas
        .borrow_mut()
        .ruler
        .list
        .set_visibility(Visibility::Export);
    assert!(!source.stamp.matches_state(&state));
    let source = Source::capture_canvas(
        "image".into(),
        state.unit_id.clone(),
        &state.canvas.borrow(),
    )
    .unwrap();
    let mut c = state.canvas.borrow_mut();
    c.editor = c.editor.export_snapshot();
    drop(c);
    assert!(!source.stamp.matches_state(&state));
}

#[test]
fn ruler_focus_resize_and_cancelled_drafts_keep_export_and_art_current_until_commit() {
    d::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use windows::Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::{Input::KeyboardAndMouse::GetCapture, WindowsAndMessaging::*},
        };
        let _apt = d::Apartment::new().unwrap();
        let state = d::State::new(
            Some(crate::image_decode::Image {
                width: 96,
                height: 96,
                pixels: [17, 33, 49, 255].repeat(96 * 96).into(),
            }),
            true,
        )
        .unwrap();
        state.canvas.borrow_mut().software_renderer = true;
        let doc = d::document_window::DocumentWindow::create(
            d::workspace_window_fixture::register(),
            state,
            false,
        )
        .unwrap();
        let state = &doc.state;
        let hwnd = doc.window.0;
        doc.show_content(SW_SHOWNOACTIVATE);
        d::context_menu::execute(hwnd, state, d::pixel_ruler_hud::TOGGLE).unwrap();
        state
            .canvas
            .borrow_mut()
            .ruler
            .list
            .set_visibility(Visibility::Export);
        let evidence = || {
            let c = state.canvas.borrow();
            let source = Source::capture_canvas("image".into(), state.unit_id.clone(), &c).unwrap();
            (d::display_snapshot::Stamp::capture(&c, None), source.stamp)
        };
        let check = |(export, art): &(d::display_snapshot::Stamp, SourceStamp), current| {
            assert_eq!(export.matches(&state.canvas.borrow(), None), current);
            assert_eq!(art.matches_state(state), current);
        };
        let png = || {
            let (image, editor) =
                d::display_snapshot::output(&state.canvas.borrow(), None).unwrap();
            export::style::Snapshot::default()
                .encoded_png(&image, &editor, 1.)
                .unwrap()
        };
        let original = evidence();
        let original_png = png();
        for msg in [WM_KILLFOCUS, WM_SIZE, WM_CANCELMODE] {
            SendMessageW(hwnd, msg, None, None);
            check(&original, true);
        }
        let send = |msg: u32, x: i32, y: i32| {
            SendMessageW(
                hwnd,
                msg,
                Some(WPARAM(usize::from(msg == WM_MOUSEMOVE))),
                Some(LPARAM(x as isize | (y as isize) << 16)),
            )
        };
        let begin_drag = || {
            send(WM_LBUTTONDOWN, 16, 20);
            send(WM_MOUSEMOVE, 72, 20);
            assert_eq!(GetCapture(), hwnd);
            assert!(state.canvas.borrow().ruler.list.draft_mark().is_some());
        };
        begin_drag();
        check(&original, true);
        assert_eq!(png(), original_png, "unfinished rulers never enter output");
        SendMessageW(hwnd, WM_KILLFOCUS, None, None);
        assert!(state.canvas.borrow().ruler.list.draft_mark().is_none());
        assert_ne!(GetCapture(), hwnd);
        check(&original, true);
        begin_drag();
        send(WM_LBUTTONUP, 72, 20);
        assert_eq!(state.canvas.borrow().ruler.list.marks.len(), 1);
        assert_ne!(
            png(),
            original_png,
            "the committed geometry changes actual PNG pixels"
        );
        check(&original, false);
        let committed = evidence();
        send(WM_LBUTTONDOWN, 72, 20);
        send(WM_LBUTTONUP, 72, 20);
        check(&committed, true); // Pressing a handle without moving it is not an edit.
        state
            .canvas
            .borrow_mut()
            .ruler
            .list
            .set_visibility(Visibility::Always);
        check(&committed, false);
        assert_eq!(png(), original_png);
    });
}
