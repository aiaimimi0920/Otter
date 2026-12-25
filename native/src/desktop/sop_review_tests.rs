//! Exercise real native controls and output on a private desktop, never the user's screen.
use super::*;
use crate::{
    desktop::{
        modal_bitmap_fixture::print_with_surface,
        workspace_window_fixture::with_private_input_desktop,
    },
    ui_text::{set_language, DisplayLanguage},
};
use std::{
    fs,
    time::{Duration, Instant},
};
use windows::Win32::System::Com::CoCreateGuid;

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
            None,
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
    print_with_surface(hwnd, "sop-review-detail", 0x090c11);
    export_sample();
    button(hwnd, Action::OpenInPin);
    let image = take_pending_pin().unwrap();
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
        let (_window, hwnd, _) = fixture(10);
        check_fields(hwnd);
        let [doc, title, note] = read(|s| s.edits).unwrap();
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
        print_with_surface(hwnd, "sop-review-zh", 0x090c11);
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
        assert!(fields::get(note).contains('\n'));
        button(hwnd, Action::Undo);
        assert_eq!(read(|s| (s.selected, s.doc.steps[0].id)), Some((0, 1)));
        button(hwnd, Action::Redo);
        assert_eq!(read(|s| s.selected), Some(2));
        button(hwnd, Action::ToggleCrop);
        settle(hwnd);
        button(hwnd, Action::OpenInPin);
        let image = take_pending_pin().unwrap();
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
        print_with_surface(hwnd, "sop-review-compact-en", 0x090c11);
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
fn mask_commits_to_disk_invalidates_undo_and_policy_blocks_unreviewed_publish() {
    with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let (_window, hwnd, path) = fixture(1);
        settle(hwnd);
        button(hwnd, Action::ToggleCrop);
        settle(hwnd);
        assert!(read(|s| s.enabled(Hit::Button(Action::Undo))).unwrap());
        let area = SopRect {
            x: 0,
            y: 0,
            width: 30,
            height: 22,
        };
        jobs::apply_mask(hwnd, Some(area));
        assert!(read(|s| s.busy() && s.preview.current().is_none()).unwrap());
        settle(hwnd);
        assert!(
            read(|s| s.doc.steps[0].redacted && !s.enabled(Hit::Button(Action::Undo))).unwrap()
        );
        let img = crate::capture_history::originals::decode_png(
            &fs::read(path.join("step-0.png")).unwrap(),
        )
        .unwrap();
        assert_eq!(&img.pixels[..4], &[0x11, 0x0c, 0x09, 0xff]);
        let out = path.join("guide.html");
        // Finish preparing a real file without pumping the UI. A policy change before
        // publication must revoke it, even if the worker has already finished.
        assert!(!session_end_ready());
        jobs::publish(hwnd, export::Destination::Html(out.clone()), false);
        let end = Instant::now() + Duration::from_secs(12);
        while !jobs::worker_finished() {
            assert!(Instant::now() < end, "export worker did not finish");
            std::thread::yield_now();
        }
        assert!(!out.exists());
        update(|s| {
            s.policy.set(PinInteractionPolicy {
                force_redaction: true,
                ..Default::default()
            })
        });
        settle(hwnd);
        assert!(!out.exists() && !read(|s| s.history.exported).unwrap());
        assert_eq!(read(|s| s.status), Some(Some("sop-review-cancelled")));
        jobs::publish(hwnd, export::Destination::Html(out.clone()), false);
        assert!(!out.exists() && !read(ReviewState::busy).unwrap());
        jobs::publish(hwnd, export::Destination::Html(out.clone()), true);
        settle(hwnd);
        assert!(fs::read_to_string(out)
            .unwrap()
            .contains("data:image/png;base64,"));
        assert!(read(|s| s.history.exported).unwrap());
        assert!(session_end_ready() && allow_exit());
        SetWindowTextW(read(|s| s.edits[0]).unwrap(), w!("Revised")).unwrap();
        assert!(!read(|s| s.history.exported).unwrap());
        update(|s| s.edit(Action::DeleteStep));
        fields::sync(false);
        jobs::refresh(hwnd);
        assert!(!read(|s| s.enabled(Hit::Button(Action::ExportHtml))).unwrap());
        print_with_surface(hwnd, "sop-review-empty", 0x090c11);
        button(hwnd, Action::Undo);
        settle(hwnd);
        assert!(read(|s| s.doc.steps[0].redacted && s.preview.current().is_some()).unwrap());
    });
}
