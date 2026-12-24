//! Verify immediate EDIT appearance and keyed draft interaction.
use super::*;

#[test]
fn f2_refills_erased_number_at_original_baseline_without_changing_profiles() {
    use crate::{
        editor::{inpaint::InpaintLayer, Tool},
        stroke_style::Color,
        tool_profiles::inpaint::MagicEraserMode,
    };
    use otter_core::{
        magic_inpaint::{inpaint_region, InpaintEngine, MaskShape},
        translation_block_layout::PixelRect,
    };
    desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let mut raw = vec![255; 400 * 240 * 4];
        for y in 65..80 {
            for x in 60..69 {
                if matches!(x, 60 | 68) || matches!(y, 65 | 72 | 79) {
                    raw[(400 * y + x) * 4..][..4].copy_from_slice(&[90, 60, 25, 255]);
                }
            }
        }
        let pixels = crate::pixels::Pixels::from(raw);
        let rect = PixelRect {
            x: 55,
            y: 60,
            width: 20,
            height: 24,
        };
        let patch = inpaint_region(
            &pixels,
            (400, 240),
            &MaskShape::Rect(rect),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap();
        let f = Fixture::with_pixels(pixels.clone());
        let f2 = || {
            SendMessageW(f.hwnd, WM_KEYDOWN, Some(WPARAM(VK_F2.0 as usize)), None);
        };
        f.state.canvas.borrow_mut().select_tool(Tool::MagicEraser);
        f2();
        assert!(f.state.inline_text.borrow().is_none());
        let (font, style) = {
            let mut c = f.state.canvas.borrow_mut();
            let layer = InpaintLayer::from_magic(
                MagicEraserMode::Rect,
                InpaintEngine::Auto,
                24.,
                Some(rect),
                vec![],
                patch,
            );
            assert!(c
                .editor
                .commit_inpaint(
                    Tool::MagicEraser,
                    vec![Point { x: 55., y: 60. }, Point { x: 75., y: 84. }],
                    layer
                )
                .unwrap());
            (c.tool_profiles.text_font.clone(), c.editor.style())
        };
        f2();
        let (_, edit) = f.handles();
        assert_eq!(GetWindowTextLengthW(edit), 0);
        assert_eq!(GetFocus(), edit);
        SetWindowTextW(edit, w!("9")).unwrap();
        SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(VK_ESCAPE.0 as usize)), None);
        assert!(f.state.inline_text.borrow().is_none());
        assert_eq!(f.state.canvas.borrow().editor.elements().len(), 1);
        f2();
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
