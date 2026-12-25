//! Verify immediate EDIT appearance and keyed draft interaction.
use super::*;

#[test]
fn auto_refill_full_width_title_keeps_first_gap_weight_and_exported_line() {
    use crate::{
        capture_history::vectors,
        editor::{Editor, Tool},
        image_decode::Image,
        stroke_style::{Color, StrokeStyle},
    };
    use desktop::{annotation_text, export, inpaint_job as job};
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let paper = Image {
            width: 400,
            height: 240,
            pixels: [24, 24, 24, 255].repeat(400 * 240).into(),
        };
        let render = |image: &Image, editor: &Editor| {
            export::decode_png(
                export::style::Snapshot::default()
                    .encoded_png(image, editor, 1.)
                    .unwrap()
                    .to_vec(),
            )
        };
        let mut editor = Editor::default();
        let label = TextAnnotation::new("暂不支持预览二进制文件", "微软雅黑", 24., true).unwrap();
        editor
            .insert_text_with_style(
                Point { x: 34., y: 64. },
                annotation_text::measure(&label).unwrap(),
                label,
                StrokeStyle::default().with_color(Color(255, 255, 255)),
            )
            .unwrap();
        let base = render(&paper, &editor);
        let f = Fixture::with_pixels(base.pixels.clone());
        {
            let mut c = f.state.canvas.borrow_mut();
            c.select_tool(Tool::MagicEraser);
            c.tool_profiles.magic_eraser.auto_refill = true;
            assert!(job::begin(&mut c, Point { x: 182., y: 66. }));
        }
        assert!(job::finish(f.hwnd, &f.state, Point { x: 230., y: 105. }));
        let start = std::time::Instant::now();
        while job::busy() {
            assert!(start.elapsed() < std::time::Duration::from_secs(10));
            job::poll(f.hwnd, &f.state);
            std::thread::yield_now();
        }
        let (_, edit) = f.handles();
        SetWindowTextW(edit, w!("二进")).unwrap();
        enter(edit);
        let c = f.state.canvas.borrow();
        assert_eq!(c.editor.elements().len(), 2);
        let stroke = &c.editor.elements()[1];
        let t = stroke.text.as_ref().unwrap();
        let metrics = annotation_text::measure_flip_metrics(t).unwrap();
        assert_eq!(
            (
                t.font_size(),
                t.bold(),
                metrics.advance_width,
                stroke.points[0].x + metrics.left_inset
            ),
            (24., true, 48., 182.)
        );
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let encoded = vectors::encode_editor(&c.editor, None, &cancel)
            .unwrap()
            .unwrap();
        let restored = vectors::restore_editor(&encoded, &base, &cancel).unwrap();
        let result = render(&base, &restored);
        for left in [182, 206] {
            let bounds = |img: &Image| {
                let mut b = (400, 240, 0, 0);
                for y in 60..110 {
                    for x in left..left + 24 {
                        if img.pixels[(y * 400 + x) * 4 + 1] > 110 {
                            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
                        }
                    }
                }
                assert!(b.0 < b.2 && b.1 < b.3);
                b
            };
            assert_eq!(
                bounds(&result),
                bounds(&base),
                "column {left}, origin {:?}",
                stroke.points[0]
            );
        }
    });
}

#[test]
fn auto_refill_after_erase_preserves_baseline_profiles_and_undo() {
    use crate::{editor::Tool, stroke_style::Color};
    use desktop::{
        edit_properties::{
            apply,
            inpaint::{MAGIC_MODE, MAGIC_REFILL},
        },
        inpaint_job as job,
    };
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut raw = vec![255; 400 * 240 * 4];
        for y in 65..80 {
            for x in 60..69 {
                if matches!(x, 60 | 68) || matches!(y, 65 | 72 | 79) {
                    raw[(400 * y + x) * 4..][..4].copy_from_slice(&[90, 60, 25, 255]);
                }
            }
        }
        let pixels = crate::pixels::Pixels::from(raw);
        let f = Fixture::with_pixels(pixels.clone());
        let toggle = |id| apply::value(&mut f.state.canvas.borrow_mut(), id, None).unwrap();
        let erase = |a: Point, b: Point| {
            assert!(job::begin(&mut f.state.canvas.borrow_mut(), a));
            assert!(job::finish(f.hwnd, &f.state, b));
        };
        let poll = || {
            let start = std::time::Instant::now();
            while job::busy() {
                assert!(start.elapsed() < std::time::Duration::from_secs(10));
                job::poll(f.hwnd, &f.state);
                std::thread::yield_now();
            }
        };
        let f2 = || {
            SendMessageW(f.hwnd, WM_KEYDOWN, Some(WPARAM(VK_F2.0 as usize)), None);
        };
        f.state.canvas.borrow_mut().select_tool(Tool::MagicEraser);
        let a = Point { x: 55., y: 60. };
        let b = Point { x: 75., y: 84. };
        erase(a, b);
        poll();
        assert_eq!(f.state.canvas.borrow().editor.elements().len(), 1);
        assert!(f.state.inline_text.borrow().is_none());
        f2();
        assert!(f.state.inline_text.borrow().is_none());
        assert!(f.state.canvas.borrow_mut().editor.undo());
        let (font, style) = {
            let c = f.state.canvas.borrow();
            (c.tool_profiles.text_font.clone(), c.editor.style())
        };
        toggle(MAGIC_REFILL);
        erase(a, b);
        toggle(MAGIC_REFILL);
        poll();
        assert!(f.state.inline_text.borrow().is_none());
        assert!(f.state.canvas.borrow_mut().editor.undo());
        toggle(MAGIC_REFILL);
        erase(a, b);
        erase(Point { x: 122., y: 98. }, Point { x: 100., y: 80. });
        poll();
        let origin = f
            .state
            .inline_text
            .borrow()
            .as_ref()
            .unwrap()
            .pending
            .borrow()
            .point;
        assert_eq!(
            origin,
            Point { x: 100., y: 80. },
            "only the last queued job opens a draft"
        );
        let (_, edit) = f.handles();
        assert_eq!(GetWindowTextLengthW(edit), 0);
        assert_eq!(GetFocus(), edit);
        SetWindowTextW(edit, w!("9")).unwrap();
        SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
        assert!(f.state.inline_text.borrow().is_none());
        assert_eq!(f.state.canvas.borrow().editor.elements().len(), 2);
        assert!(f.state.canvas.borrow_mut().editor.undo());
        f2();
        assert!(f.state.inline_text.borrow().is_none());
        assert!(f.state.canvas.borrow_mut().editor.undo());
        erase(b, a);
        poll();
        let (_, edit) = f.handles();
        {
            let session = f.state.inline_text.borrow();
            let pending = session.as_ref().unwrap().pending.borrow();
            assert_eq!(pending.font.font_size(), 19.);
            assert_eq!(pending.style.color(), Color(25, 60, 90));
        }
        assert_eq!(GetFocus(), edit);
        SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
        assert!(f.state.canvas.borrow_mut().editor.undo());
        toggle(MAGIC_MODE);
        erase(Point { x: 70., y: 72. }, Point { x: 59., y: 72. });
        poll();
        let (_, edit) = f.handles();
        SetWindowTextW(edit, w!("6")).unwrap();
        enter(edit);
        let mut c = f.state.canvas.borrow_mut();
        assert!(f.state.inline_text.borrow().is_none());
        assert_eq!(c.tool_profiles.text_font, font);
        assert_eq!(c.editor.style(), style);
        assert_eq!(c.editor.elements().len(), 2);
        let s = &c.editor.elements()[1];
        assert_eq!(s.tool, Tool::Text);
        assert_eq!(s.color, Color(25, 60, 90));
        assert!(s.fill.is_none());
        let t = s.text.as_ref().unwrap();
        assert_eq!(t.content(), "6");
        assert_eq!(t.font_size(), 19.);
        let m = desktop::annotation_text::measure_flip_metrics(t).unwrap();
        assert!((s.points[0].y + m.baseline_from_top - 80.).abs() < 0.01);
        assert_eq!(s.points[0].x + m.left_inset, 59.);
        assert!(c.image.as_ref().unwrap().pixels.same_storage(&pixels));
        assert!(c.editor.undo());
        assert_eq!(c.editor.elements().len(), 1);
        assert_eq!(c.editor.elements()[0].tool, Tool::MagicEraser);
        assert!(c.editor.redo());
        assert_eq!(c.editor.elements()[1].text.as_ref().unwrap().content(), "6");
    });
}

#[test]
fn fixed_width_draft_keeps_model_width_and_rounds_both_fill_layers() {
    use crate::stroke_style::{Color, PaintAlpha};
    unsafe {
        let f = Fixture::new();
        {
            let mut canvas = f.state.canvas.borrow_mut();
            canvas.tool_profiles.text_box = crate::text_annotation::TextBox::new(50.0, 4.0);
            let style = canvas
                .editor
                .style()
                .with_fill(Some(Color(21, 61, 101)))
                .with_corner_radius_value(8.0)
                .unwrap()
                .with_paint_alpha(PaintAlpha::new(1.0, 0.5).unwrap());
            canvas.editor.set_style(style);
        }
        let (popup, edit) = f.start();
        let mut r = RECT::default();
        GetClientRect(edit, &mut r).unwrap();
        let scale =
            f.state.canvas.borrow().viewport.scale * GetDpiForWindow(f.hwnd).max(96) as f32 / 96.0;
        assert_eq!(r.right, (50.0 * scale).round() as i32);
        let backing = GetWindow(popup, GW_HWNDNEXT).unwrap();
        assert_eq!(GetWindow(backing, GW_OWNER).unwrap(), f.hwnd);
        for hwnd in [popup, backing] {
            let rgn = CreateRectRgn(0, 0, 0, 0);
            assert_ne!(GetWindowRgn(hwnd, rgn), RGN_ERROR);
            assert!(!PtInRegion(rgn, 0, 0).as_bool());
            assert!(PtInRegion(rgn, r.right / 2, 4).as_bool());
            DeleteObject(rgn.into()).ok().unwrap();
        }
        finish(f.hwnd, &f.state, false).unwrap();
    }
}

#[test]
fn draft_and_commit_use_selected_fill_ink_size_and_family() {
    use crate::stroke_style::Color;
    unsafe {
        let f = Fixture::new();
        {
            let mut canvas = f.state.canvas.borrow_mut();
            assert!(canvas.editor.style().fill().is_none());
            let style = canvas
                .editor
                .style()
                .with_color(Color(13, 65, 210))
                .with_fill(Some(Color(240, 221, 115)));
            canvas.editor.set_style(style);
            canvas.tool_profiles.text_font =
                crate::text_annotation::TextFont::new("Consolas", 31.0, true).unwrap();
        }
        let (popup, edit) = f.start();
        let bitmap = crate::software_dib::Bitmap::new(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: 8,
                height: 8,
            },
        )
        .unwrap();
        let dc = bitmap.dc();
        SendMessageW(
            popup,
            WM_CTLCOLOREDIT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(edit.0 as isize)),
        );
        assert_eq!(GetTextColor(dc), COLORREF(0xd2410d));
        assert_eq!(GetBkColor(dc), COLORREF(0x73ddf0));
        let font = SendMessageW(edit, WM_GETFONT, None, None);
        let mut log = LOGFONTW::default();
        assert!(
            GetObjectW(
                HGDIOBJ(font.0 as *mut _),
                std::mem::size_of::<LOGFONTW>() as i32,
                Some((&mut log as *mut LOGFONTW).cast())
            ) > 0
        );
        assert_eq!(log.lfWeight, FW_BOLD.0 as i32);
        assert_eq!(
            log.lfHeight,
            -(31.0 * GetDpiForWindow(f.hwnd).max(96) as f32 / 96.0).round() as i32
        );
        assert_eq!(String::from_utf16_lossy(&log.lfFaceName[..8]), "Consolas");
        SetWindowTextW(edit, w!("即时样式")).unwrap();
        enter(edit);
        let canvas = f.state.canvas.borrow();
        let stroke = &canvas.editor.elements()[0];
        assert_eq!(stroke.fill, Some(Color(240, 221, 115)));
        assert_eq!(stroke.color, Color(13, 65, 210));
        assert_eq!(stroke.text.as_ref().unwrap().font_size(), 31.0);
    }
}
#[test]
fn transparent_draft_is_color_keyed_and_owned_background_click_does_not_submit() {
    unsafe {
        let f = Fixture::new();
        let (popup, edit) = f.start();
        assert_ne!(
            GetWindowLongW(popup, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0,
            0
        );
        let mut key = COLORREF::default();
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        GetLayeredWindowAttributes(popup, Some(&mut key), None, Some(&mut flags)).unwrap();
        assert!(flags.contains(LWA_COLORKEY));
        let mut pt = POINT { x: 10, y: 10 };
        ClientToScreen(edit, &mut pt).ok().unwrap();
        assert!(before_message(
            f.hwnd,
            &f.state,
            &MSG {
                hwnd: f.hwnd,
                message: WM_LBUTTONDOWN,
                pt,
                ..Default::default()
            }
        ));
        SendMessageW(edit, WM_LBUTTONUP, None, None);
        assert_eq!(GetFocus(), edit);
        assert!(f.state.inline_text.borrow().is_some());
        assert!(f.state.canvas.borrow().editor.elements().is_empty());
    }
}

#[test]
fn reediting_translucent_fill_hides_committed_text_and_restores_it_on_cancel() {
    use crate::stroke_style::{Color, PaintAlpha};
    unsafe {
        let f = Fixture::new();
        {
            let mut canvas = f.state.canvas.borrow_mut();
            let style = canvas
                .editor
                .style()
                .with_fill(Some(Color(21, 61, 101)))
                .with_paint_alpha(PaintAlpha::new(1.0, 128.0 / 255.0).unwrap());
            canvas.editor.set_style(style);
        }
        let (_, edit) = f.start();
        SetWindowTextW(edit, w!("底色")).unwrap();
        enter(edit);
        {
            let mut canvas = f.state.canvas.borrow_mut();
            canvas.selected = Some((0, canvas.editor.revision()));
        }
        super::super::super::edit_selected(f.hwnd, &f.state);
        let (popup, _) = f.handles();
        assert_eq!(f.state.canvas.borrow().inline_text_hidden, Some(0));
        let backing = GetWindow(popup, GW_HWNDNEXT).unwrap();
        assert_eq!(GetWindow(backing, GW_OWNER).unwrap(), f.hwnd);
        let mut alpha = 0;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        GetLayeredWindowAttributes(backing, None, Some(&mut alpha), Some(&mut flags)).unwrap();
        assert_eq!(alpha, 128);
        assert_eq!(flags, LWA_ALPHA);
        finish(f.hwnd, &f.state, false).unwrap();
        let canvas = f.state.canvas.borrow();
        assert_eq!(canvas.inline_text_hidden, None);
        assert_eq!(canvas.editor.elements()[0].fill, Some(Color(21, 61, 101)));
        assert!(!IsWindow(Some(backing)).as_bool());
    }
}
