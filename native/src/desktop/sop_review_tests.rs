//! Exercise real native controls and output on a private desktop, never the user's screen.
use super::*;
use crate::{
    desktop::workspace_window_fixture::with_private_input_desktop,
    ui_text::{set_language, DisplayLanguage},
};
use std::{
    fs,
    time::{Duration, Instant},
};
use windows::Win32::System::Com::CoCreateGuid;
#[path = "sop_review_reader_tests.rs"]
mod reader_tests;
#[path = "sop_review_transfer_tests.rs"]
mod transfer_tests;

#[test]
fn shared_layout_clamps_scroll_hits_and_maps_masks_back_to_full_frame() {
    for (w, h, dpi) in [
        (676, 428, 96),
        (1024, 620, 144),
        (1900, 1100, 192),
        (1440, 900, 96),
        (800, 560, 240),
    ] {
        let l = Layout::new(w, h, dpi);
        let max = l.max_scroll(64);
        assert_eq!(l.visible(64, max).end, 64);
        assert_eq!(l.reveal(63, 64, 0.), max);
        assert_eq!(l.reveal(0, 64, max), 0.);
        assert_eq!(l.max_scroll(1), 0.);
        let last = l.row(63, max);
        assert!(last.bottom <= l.list.bottom + 0.1);
        assert_eq!(l.hit((32., last.top + 10.), 64, max), Some(Hit::Row(63)));
        assert_eq!(l.hit((32., last.bottom + 1.), 64, max), None);
        assert!(l.fields[1].top > l.stage.bottom && l.stage.bottom - l.stage.top > 90.);
        for (a, r) in l.buttons() {
            assert!(
                r.left >= 0. && r.right <= l.w && r.bottom <= l.h && r.top >= 0.,
                "{a:?}"
            );
            assert_eq!(
                l.hit(((r.left + r.right) / 2., (r.top + r.bottom) / 2.), 64, max),
                Some(Hit::Button(a))
            );
        }
    }
    let src = SopRect {
        x: 430,
        y: 206,
        width: 800,
        height: 400,
    };
    let dst = layout::rect(120., 60., 520., 260.);
    assert_eq!(
        layout::source_area(src, dst, (210.2, 120.), (110., 180.1)),
        Some(SopRect {
            x: 430,
            y: 326,
            width: 181,
            height: 121
        })
    );
    assert_eq!(
        layout::source_area(src, dst, (119., 120.), (400., 160.)),
        None
    );
    let mut view = layout::Inspection::default();
    let anchor = (213., 122.);
    view.adjust(dst, dst, anchor, 9., (0., 0.));
    let detail = view.image(dst, 800, 400);
    let before = layout::source_area(src, dst, anchor, anchor).unwrap();
    let after = layout::source_area(src, detail, anchor, anchor).unwrap();
    assert!(after.x.abs_diff(before.x) <= 1 && after.y.abs_diff(before.y) <= 1);
    view.adjust(dst, detail, anchor, 30., (-1e5, 1e5));
    assert_eq!(view.scale(), 16.);
    let clamped = view.image(dst, 800, 400);
    assert!((clamped.right - dst.right).abs() < 0.01 && (clamped.top - dst.top).abs() < 0.01);
    view.adjust(dst, clamped, anchor, -32., (0., 0.));
    assert_eq!(view.scale(), 1.);
    assert_eq!(view.image(dst, 800, 400), dst);
}

struct Window(DisplayLanguage);
impl Drop for Window {
    fn drop(&mut self) {
        shutdown();
        set_language(self.0);
    }
}
unsafe fn fixture(n: usize) -> (Window, HWND, PathBuf) {
    let guard = Window(crate::ui_text::current_language());
    set_language(DisplayLanguage::SimplifiedChinese);
    let path = std::env::temp_dir().join(format!("otter-guide-{:?}", CoCreateGuid().unwrap()));
    fs::create_dir(&path).unwrap();
    let mut doc = SopDocument::new("导出第一份截图教程");
    // Optional visual test input: a non-sensitive PNG from another isolated HWND fixture.
    let bytes = if let Some(file) = std::env::var_os("OTTER_TEST_SOP_FRAME") {
        fs::read(file).unwrap()
    } else {
        export::encode_png_bytes(864, 500, &[86, 62, 48, 255].repeat(864 * 500)).unwrap()
    };
    let frame = crate::capture_history::originals::decode_png(&bytes).unwrap();
    let (w, h) = (frame.width, frame.height);
    for i in 0..n {
        let name = format!("step-{i}.png");
        fs::write(path.join(&name), &bytes).unwrap();
        // Locations are relative to the expanded export dialog used for the visual pass.
        let (title, x, y) = [
            ("选择保存格式", 134, 120),
            ("调整图像质量", 300, 190),
            ("打开美化边框", 214, 247),
            ("选择背景色", 81, 342),
            ("设置画面比例", 131, 393),
            ("调整边距和圆角", 159, 462),
            ("检查导出预览", 546, 86),
            ("填写文件名", 123, 678),
            ("选择保存位置", 319, 720),
            ("保存截图副本", 590, 790),
        ][i];
        doc.push(
            title,
            "",
            name,
            (w, h),
            (w * x / 672, h * y / 820),
            otter_core::sop_document::visual_control(
                &frame.pixels,
                (w, h),
                (w * x / 672, h * y / 820),
            ),
            if i == 0 {
                StepCropMode::Full
            } else {
                StepCropMode::Focus
            },
        )
        .unwrap();
    }
    let hwnd = open(doc, path.clone()).unwrap();
    (guard, hwnd, path)
}
unsafe fn settle(hwnd: HWND) {
    let end = Instant::now() + Duration::from_secs(12);
    while read(|s| s.timer).unwrap() {
        assert!(Instant::now() < end, "review worker did not finish");
        jobs::tick(hwnd);
        std::thread::yield_now();
    }
}
unsafe fn press(hwnd: HWND, msg: u32, p: Pos) {
    let sc = read(|s| s.layout.dpi / 96.).unwrap();
    let lp = LPARAM(((p.0 * sc).round() as isize) | (((p.1 * sc).round() as isize) << 16));
    SendMessageW(hwnd, msg, None, Some(lp));
}
unsafe fn button(hwnd: HWND, a: Action) {
    let r = read(|s| s.layout.buttons().find(|(act, _)| *act == a).unwrap().1).unwrap();
    for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
        press(hwnd, m, (r.left + 6., r.top + 8.));
    }
}
unsafe fn check_fields(hwnd: HWND) {
    let (edits, l) = read(|s| (s.edits, s.layout)).unwrap();
    for (e, r) in edits.into_iter().zip(l.fields) {
        let mut bounds = RECT::default();
        GetWindowRect(e, &mut bounds).unwrap();
        let mut p = POINT {
            x: bounds.left,
            y: bounds.top,
        };
        assert!(ScreenToClient(hwnd, &mut p).as_bool());
        let sc = l.dpi / 96.;
        assert!(
            (p.x as f32 - (r.left + 9.) * sc).abs() <= 1.
                && (p.y as f32 - (r.top + 7.) * sc).abs() <= 1.
        );
        assert!(p.y + bounds.bottom - bounds.top <= (r.bottom * sc).ceil() as i32);
    }
}

fn export_sample() {
    let Some(out) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") else {
        return;
    };
    let out = PathBuf::from(out);
    let (mut doc, dir) = read(|s| (s.doc.clone(), s.temp_dir.clone())).unwrap();
    doc.steps.truncate(3);
    let stop = std::sync::atomic::AtomicBool::new(false);
    for dest in [
        export::Destination::Png(out.join("sop-guide.png")),
        export::Destination::Inline(out.join("sop-inline.png")),
        export::Destination::Html(out.join("sop-guide.html")),
    ] {
        let export::Prepared::File(file) = export::generate(dest, &doc, &dir, &stop).unwrap()
        else {
            panic!("expected a staged guide");
        };
        file.commit(&stop).unwrap();
    }
}

unsafe fn inspect_detail(hwnd: HWND) {
    let (doc, dst, dpi) =
        read(|s| (s.doc.clone(), s.stage_image().unwrap(), s.layout.dpi)).unwrap();
    let anchor = (
        dst.left + (dst.right - dst.left) * 0.35,
        dst.top + (dst.bottom - dst.top) * 0.22,
    );
    let mut pt = POINT {
        x: (anchor.0 * dpi / 96.).round() as i32,
        y: (anchor.1 * dpi / 96.).round() as i32,
    };
    assert!(ClientToScreen(hwnd, &mut pt).as_bool());
    let lp = LPARAM(pt.x as u16 as isize | ((pt.y as u16 as isize) << 16));
    SendMessageW(hwnd, WM_MOUSEWHEEL, Some(WPARAM((120 * 6) << 16)), Some(lp));
    assert!(read(|s| s.inspection.scale() > 3.).unwrap());
    let old = read(|s| s.stage_image().unwrap()).unwrap();
    press(hwnd, WM_LBUTTONDOWN, anchor);
    let end = (anchor.0 - 45., anchor.1 - 22.);
    press(hwnd, WM_MOUSEMOVE, end);
    press(hwnd, WM_LBUTTONUP, end);
    assert!(read(|s| {
        let moved = s.stage_image().unwrap();
        (moved.left < old.left || moved.top < old.top)
            && s.doc.steps == doc.steps
            && s.doc.title == doc.title
    })
    .unwrap());
    reader_tests::theme_pair(hwnd, "sop-review-detail");
    export_sample();
    button(hwnd, Action::OpenInPin);
    let image = take_pending_pin().unwrap().image;
    assert_eq!((image.width, image.height), doc.steps[0].frame_size);
    let key = MSG {
        hwnd,
        message: WM_KEYDOWN,
        wParam: WPARAM(VK_0.0 as usize),
        ..Default::default()
    };
    assert!(translate(&key));
    assert_eq!(read(|s| s.stage_image().unwrap()), Some(dst));
}

#[test]
fn review_native_fields_drag_and_undo_keep_current_step_and_exported_preview() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let (_window, hwnd, dir) = fixture(10);
        let escape = MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(27),
            ..Default::default()
        };
        assert!(translate(&escape));
        assert!(IsWindow(Some(hwnd)).as_bool() && dir.is_dir());
        assert_eq!(read(|s| s.doc.steps.len()), Some(10));
        check_fields(hwnd);
        let [doc, title, note, serial] = read(|s| s.edits).unwrap();
        assert_eq!(fields::get(serial), "1");
        SetWindowTextW(serial, w!("85")).unwrap();
        assert_eq!(read(|s| s.doc.steps[0].number(0)), Some(85));
        button(hwnd, Action::Undo);
        assert_eq!(fields::get(serial), "1");
        button(hwnd, Action::Redo);
        assert_eq!(fields::get(serial), "85");
        // WM_SETTEXT does not notify the owner of a multiline EDIT. Perform a user edit.
        use windows::Win32::UI::Controls::{EM_CANUNDO, EM_REPLACESEL, EM_SETSEL};
        SendMessageW(
            note,
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(
                w!("选择 JPEG 格式。\r\n下一步可调整图像质量。").0 as isize,
            )),
        );
        assert_eq!(
            read(|s| s.doc.steps[0].note.clone()).unwrap(),
            "选择 JPEG 格式。\n下一步可调整图像质量。"
        );
        assert_ne!(
            GetWindowLongPtrW(note, GWL_STYLE) & ES_MULTILINE as isize,
            0
        );
        settle(hwnd);
        reader_tests::theme_pair(hwnd, "sop-review-zh");
        inspect_detail(hwnd);
        let l = read(|s| s.layout).unwrap();
        press(hwnd, WM_LBUTTONDOWN, (40., l.row(0, 0.).top + 20.));
        assert_eq!(GetCapture(), hwnd);
        fields::resize(hwnd);
        assert_ne!(GetCapture(), hwnd);
        assert!(read(|s| s.press.is_none()).unwrap());
        press(hwnd, WM_LBUTTONDOWN, (40., l.row(0, 0.).top + 20.));
        press(hwnd, WM_LBUTTONUP, (40., l.row(2, 0.).top + 20.));
        assert_eq!(read(|s| (s.selected, s.doc.steps[2].id)), Some((2, 1)));
        assert_eq!(fields::get(serial), "85");
        SetWindowTextW(serial, w!("")).unwrap();
        assert_eq!(read(|s| s.doc.steps[2].number(2)), Some(3));
        button(hwnd, Action::Undo);
        assert!(fields::get(note).contains('\n'));
        button(hwnd, Action::Undo);
        assert_eq!(read(|s| (s.selected, s.doc.steps[0].id)), Some((0, 1)));
        button(hwnd, Action::Redo);
        assert_eq!(read(|s| s.selected), Some(2));
        button(hwnd, Action::ToggleCrop);
        settle(hwnd);
        button(hwnd, Action::OpenInPin);
        let image = take_pending_pin().unwrap().image;
        assert!(read(|s| s
            .preview
            .current()
            .unwrap()
            .pixels
            .same_storage(&image.pixels))
        .unwrap());
        assert!(image.width <= 560 && image.height <= 340 && take_pending_pin().is_none());
        set_language(DisplayLanguage::English);
        refresh_language();
        MoveWindow(hwnd, 0, 0, 732, 505, true).unwrap();
        check_fields(hwnd);
        assert_eq!(fields::get(title), "选择保存格式");
        assert_eq!(fields::get(doc), "导出第一份截图教程");
        assert!(fields::get(note).contains("\n下一步"));
        settle(hwnd);
        reader_tests::theme_pair(hwnd, "sop-review-compact-en");
        let key = MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_END.0 as usize),
            ..Default::default()
        };
        update(|s| s.focus = Focus::List);
        assert!(translate(&key));
        assert!(read(|s| s.selected == 9 && s.scroll == s.layout.max_scroll(10)).unwrap());
        // Delete some text, then navigate to a different step with the same empty note.
        SetWindowTextW(note, w!("step-specific text")).unwrap();
        SendMessageW(note, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        SendMessageW(
            note,
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(w!("").0 as isize)),
        );
        assert!(fields::get(note).is_empty());
        assert_ne!(SendMessageW(note, EM_CANUNDO, None, None).0, 0);
        update(|s| s.select(8));
        fields::sync(false);
        assert_eq!(SendMessageW(note, EM_CANUNDO, None, None).0, 0);
        assert!(fields::get(note).is_empty());
    });
}

#[test]
fn sop_auto_masks_undo_as_a_batch_and_clear_without_overwriting_edited_titles() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let (_window, hwnd, _) = fixture(2);
        let area = SopRect {
            x: 10,
            y: 20,
            width: 80,
            height: 20,
        };
        update(|s| {
            for step in &mut s.doc.steps {
                step.title = "test@example.com".into();
                export::attach_masks(step, vec![area]);
            }
            s.history = model::History::initial(&s.doc);
        });
        jobs::refresh(hwnd);
        settle(hwnd);
        button(hwnd, Action::Undo);
        assert!(read(|s| s
            .doc
            .steps
            .iter()
            .all(|t| !t.has_masks() && t.title == "test@example.com"))
        .unwrap());
        button(hwnd, Action::Redo);
        assert!(read(|s| s
            .doc
            .steps
            .iter()
            .all(|t| t.masks == [area] && t.title == "•••"))
        .unwrap());
        SetWindowTextW(read(|s| s.edits[1]).unwrap(), w!("New title")).unwrap();
        button(hwnd, Action::ClearMasks);
        assert!(read(|s| !s.doc.steps[0].has_masks()
            && s.doc.steps[0].title == "New title"
            && s.doc.steps[1].masks == [area])
        .unwrap());
        button(hwnd, Action::Undo);
        assert!(
            read(|s| s.doc.steps[0].masks == [area] && s.doc.steps[0].title == "New title")
                .unwrap()
        );
    });
}

#[test]
fn sop_masks_survive_pin_transfer_and_remain_undoable_after_export() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let (_window, hwnd, path) = fixture(1);
        settle(hwnd);
        button(hwnd, Action::ToggleCrop);
        settle(hwnd);
        assert!(read(|s| s.enabled(Hit::Button(Action::Undo))).unwrap());
        let original = fs::read(path.join("step-0.png")).unwrap();
        let dst = read(|s| s.stage_image().unwrap()).unwrap();
        let a = (dst.left + 9., dst.top + 8.);
        let b = (a.0 + 60., a.1 + 22.);
        press(hwnd, WM_LBUTTONDOWN, a);
        press(hwnd, WM_LBUTTONUP, b);
        assert!(read(|s| s.step().unwrap().control_box.is_some()).unwrap());
        button(hwnd, Action::Undo);
        settle(hwnd);
        button(hwnd, Action::Mask);
        press(hwnd, WM_LBUTTONDOWN, a);
        press(hwnd, WM_MOUSEMOVE, b);
        reader_tests::theme_pair(hwnd, "sop-review-mask-drag");
        assert_eq!(GetCapture(), hwnd);
        press(hwnd, WM_LBUTTONUP, b);
        settle(hwnd);
        let count = || read(|s| s.step().unwrap().masks.len()).unwrap();
        assert_eq!(count(), 1);
        for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            press(hwnd, msg, (a.0 + 6., a.1 + 6.));
        }
        assert_eq!(count(), 0);
        button(hwnd, Action::Undo);
        settle(hwnd);
        assert_eq!(count(), 1);
        button(hwnd, Action::OpenInPin);
        let pin = take_pending_pin().unwrap();
        assert_eq!(pin.masks.len(), 1);
        let mask = pin.masks[0];
        let offset = ((mask.y + 1) * pin.image.width + mask.x + 1) as usize * 4;
        assert_eq!(
            read(|s| s.preview.current().unwrap().pixels[offset..offset + 4].to_vec()).unwrap(),
            [17, 12, 9, 255]
        );
        assert_ne!(&pin.image.pixels[offset..offset + 4], &[17, 12, 9, 255]);
        let pin_state = crate::desktop::State::from_prepared(pin.prepare().unwrap()).unwrap();
        let editor = &mut pin_state.canvas.borrow_mut().editor;
        assert_eq!(editor.elements().len(), 1);
        assert!(editor.undo() && editor.elements().is_empty());
        assert!(editor.redo() && editor.elements().len() == 1);
        button(hwnd, Action::ClearMasks);
        assert_eq!(count(), 0);
        button(hwnd, Action::Undo);
        settle(hwnd);
        assert_eq!(count(), 1);
        reader_tests::theme_pair(hwnd, "sop-review-layers");
        let out = path.join("guide.html");
        // Cancelling between staging and publication must still discard the staged file.
        assert!(!session_end_ready());
        jobs::publish(hwnd, export::Destination::Html(out.clone()));
        let end = Instant::now() + Duration::from_secs(12);
        while !jobs::worker_finished() {
            assert!(Instant::now() < end, "export worker did not finish");
            std::thread::yield_now();
        }
        assert!(!out.exists());
        jobs::cancel(hwnd);
        settle(hwnd);
        assert!(!out.exists() && !read(|s| s.history.exported).unwrap());
        assert_eq!(read(|s| s.status), Some(Some("sop-review-cancelled")));
        jobs::publish(hwnd, export::Destination::Html(out.clone()));
        settle(hwnd);
        assert!(fs::read_to_string(out)
            .unwrap()
            .contains("data:image/png;base64,"));
        assert!(read(|s| s.history.exported).unwrap());
        assert!(session_end_ready() && allow_exit());
        assert_eq!(fs::read(path.join("step-0.png")).unwrap(), original);
        button(hwnd, Action::Undo);
        assert_eq!(count(), 0);
        button(hwnd, Action::Redo);
        assert_eq!(count(), 1);
        SetWindowTextW(read(|s| s.edits[0]).unwrap(), w!("Revised")).unwrap();
        assert!(!read(|s| s.history.exported).unwrap());
        button(hwnd, Action::DeleteStep);
        assert!(!read(|s| s.enabled(Hit::Button(Action::ExportHtml))).unwrap());
        reader_tests::theme_pair(hwnd, "sop-review-empty");
        button(hwnd, Action::Undo);
        settle(hwnd);
        assert!(
            read(|s| !s.doc.steps[0].masks.is_empty() && s.preview.current().is_some()).unwrap()
        );
    });
}
