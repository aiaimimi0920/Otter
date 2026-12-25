//! End-to-end window tests for the independent Callout Bubble tool (3-stage workflow, 3 colors, freehand curve, H/V alignment) and Plain Text gesture boxes.
use super::*;
use crate::{
    desktop::{self, export, text_input},
    stroke_style::Color,
    text_annotation::{TextAlignH, TextAlignV},
    viewport::Point,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;

#[test]
fn text_sample_button_matches_pixels_then_places_one_editable_label() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let hwnd = f.owner.0;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let mut pixels = [24, 24, 24, 255].repeat(320 * 220);
        for start in (30..130).step_by(10) {
            for y in 20..36 {
                for x in 0..7 {
                    if x == 0 || x == 6 || y == 20 || y == 35 {
                        let i = (y * 320 + start + x) * 4;
                        pixels[i..i + 4].copy_from_slice(&[40, 180, 245, 255]);
                    }
                }
            }
        }
        f.state
            .canvas
            .borrow_mut()
            .replace_image(crate::image_decode::Image {
                width: 320,
                height: 220,
                pixels: pixels.into(),
            })
            .unwrap();
        desktop::context_menu::execute(hwnd, &f.state, 0x58).unwrap();
        refresh(&f.state);
        let mut c = f.state.canvas.borrow_mut();
        c.viewport = crate::viewport::Viewport {
            origin: Point::default(),
            scale: 96. / GetDpiForWindow(hwnd) as f32,
        };
        let original = c.editor.document_stamp();
        let before = c.editor.style();
        drop(c);
        let p = |x: i32, y: i32| Some(LPARAM(((y << 16) | x) as isize));
        let toggle = || {
            SendMessageW(
                property(&f, edit_properties::TEXT_SAMPLE),
                BM_CLICK,
                None,
                None,
            );
            dispatch_property(&f);
        };
        toggle();
        assert!(f.state.canvas.borrow().text_sample_armed);
        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(27)), None);
        assert!(!f.state.canvas.borrow().text_sample_armed);
        assert_eq!(f.state.canvas.borrow().editor.style(), before);
        toggle();
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(18, 12));
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(144, 44));
        SendMessageW(hwnd, WM_CANCELMODE, None, None);
        assert!(!f.state.canvas.borrow().text_sample_armed);
        assert!(f.state.canvas.borrow().text_box_drag.is_none());
        assert_eq!(f.state.canvas.borrow().editor.style(), before);
        toggle();
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(144, 44));
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(80, 35));
        assert!(f.state.canvas.borrow().blocks_wheel());
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(18, 12));
        assert!(f.state.inline_text.borrow().is_none());
        let c = f.state.canvas.borrow();
        assert!(original.matches(&c.editor));
        assert!(!c.text_sample_armed && c.text_box_drag.is_none());
        assert!(c.editor.elements().is_empty());
        assert_eq!(c.tool, Tool::Text);
        assert_eq!(c.editor.style().color(), Color(245, 180, 40));
        assert_eq!(c.tool_profiles.text_font.font_size(), 21.);
        drop(c);
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(20, 80));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(20, 80));
        SetWindowTextW(GetFocus(), windows::core::w!("Sample")).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        let mut c = f.state.canvas.borrow_mut();
        assert_eq!(c.editor.elements().len(), 1);
        let stroke = &c.editor.elements()[0];
        let label = stroke.text.as_ref().unwrap();
        assert_eq!(label.content(), "Sample");
        assert_eq!(
            (label.family(), label.font_size(), label.bold()),
            ("Segoe UI", 21., false)
        );
        assert_eq!(stroke.color, Color(245, 180, 40));
        c.editor.set_style(before);
        c.tool_profiles.text_font =
            crate::text_annotation::TextFont::new("Consolas", 32., true).unwrap();
        let stamp = c.editor.document_stamp();
        drop(c);
        refresh(&f.state);
        toggle();
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(28, 86));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(72, 106));
        assert!(f.state.inline_text.borrow().is_none());
        let c = f.state.canvas.borrow();
        assert!(stamp.matches(&c.editor));
        assert_eq!(c.editor.style().color(), Color(245, 180, 40));
        assert_eq!(c.tool_profiles.text_font.family(), "Segoe UI");
        assert_eq!(c.tool_profiles.text_font.font_size(), 21.);
        assert!(!c.tool_profiles.text_font.bold());
        drop(c);
        // With a label present sample only the composed crop, not the whole image.
        f.state.canvas.borrow_mut().editor.set_style(before);
        refresh(&f.state);
        toggle();
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(18, 12));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(144, 44));
        let c = f.state.canvas.borrow();
        assert_eq!(c.editor.style().color(), Color(245, 180, 40));
        assert!(stamp.matches(&c.editor));
        drop(c);
        toggle();
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(174, 12));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(277, 44));
        let c = f.state.canvas.borrow();
        assert_eq!(c.editor.style().color(), Color(245, 180, 40));
        assert_eq!(c.tool_profiles.text_font.font_size(), 21.);
        assert!(!c.text_sample_armed && f.state.inline_text.borrow().is_none());
        assert!(stamp.matches(&c.editor));
    });
}

#[test]
fn callout_peer_tool_three_stage_workflow_colors_curve_and_alignment_roundtrip() {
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
                height: 220,
                pixels: [81, 91, 101, 255].repeat(320 * 220).into(),
            })
            .unwrap();

        // Activate independent Callout Bubble peer tool (command 0x21f6)
        desktop::context_menu::execute(hwnd, &f.state, desktop::tool_commands::CALLOUT).unwrap();
        refresh(&f.state);
        assert!(f.state.canvas.borrow().tool_profiles.callout);

        let dpi = GetDpiForWindow(hwnd) as f32;
        f.state.canvas.borrow_mut().viewport = crate::viewport::Viewport {
            origin: Point::default(),
            scale: 96. / dpi,
        };
        f.state.canvas.borrow_mut().software_renderer = true;
        software_host(hwnd);

        let p = |x: i32, y: i32| Some(LPARAM(((y << 16) | x) as isize));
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

        // Cycle H-align -> Center and V-align -> Middle via secondary bar buttons
        for id in [edit_properties::TEXT_ALIGN_H, edit_properties::TEXT_ALIGN_V] {
            SendMessageW(property(&f, id), BM_CLICK, None, None);
            dispatch_property(&f);
        }
        assert_eq!(
            f.state.canvas.borrow().tool_profiles.text_align_h,
            TextAlignH::Center
        );
        assert_eq!(
            f.state.canvas.borrow().tool_profiles.text_align_v,
            TextAlignV::Middle
        );

        // Stage 1: Drag box (72, 36) -> (212, 96)
        let under = pixel(100, 50);
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(72, 36));
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(212, 96));
        assert!(f.state.inline_text.borrow().is_none());
        assert!(f.state.canvas.borrow().callout_drag.is_some());
        assert_ne!(pixel(100, 50), under, "stage 1 box preview visible");
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(212, 96));
        assert!(
            f.state.inline_text.borrow().is_none(),
            "stage 1 release advances to stage 2 leader aiming"
        );

        // Stage 2 (straight leader): aim & click at (16, 66)
        let under_leader = pixel(44, 66);
        SendMessageW(hwnd, WM_MOUSEMOVE, None, p(16, 66));
        assert_ne!(
            pixel(44, 66),
            under_leader,
            "stage 2 live straight leader preview"
        );
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(16, 66));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(16, 66));

        // Stage 3: Inline typing with DirectWrite cover
        let edit = GetFocus();
        assert!(
            GetWindow(edit, GW_CHILD).is_ok(),
            "DirectWrite cover over real EDIT in stage 3"
        );
        let content = "Three-stage 中文气泡";
        SetWindowTextW(edit, &windows::core::HSTRING::from(content)).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();

        {
            let mut c = f.state.canvas.borrow_mut();
            let s = &c.editor.elements()[0];
            let text = s.text.as_ref().unwrap();
            assert_eq!(text.content(), content);
            assert_eq!(text.callout(), Some(Point { x: 16., y: 66. }));
            assert_eq!(text.align_h(), TextAlignH::Center);
            assert_eq!(text.align_v(), TextAlignV::Middle);
            assert_eq!(text.leader_color(), Some((Color(239, 68, 68), 1.0)));
            assert!((s.points[0].x - 72.).abs() < 0.01);
            assert!((s.points[1].x - 212.).abs() < 0.01);
            assert!((s.points[1].y - s.points[0].y - 60.).abs() < 1.0);

            let baseline = |t: &crate::text_annotation::TextAnnotation| {
                desktop::annotation_text::measure_flip_metrics(t)
                    .unwrap()
                    .baseline_from_top
            };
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
            let rt = restored.editor.elements()[0].text.as_ref().unwrap();
            assert_eq!(rt.align_h(), TextAlignH::Center);
            assert_eq!(rt.align_v(), TextAlignV::Middle);
            assert_eq!(rt.leader_color(), Some((Color(239, 68, 68), 1.0)));

            let render = |e: &crate::editor::Editor| {
                let bytes = export::style::Snapshot::default()
                    .encoded_png(c.image.as_ref().unwrap(), e, 1.)
                    .unwrap();
                export::decode_png(bytes.to_vec())
            };
            assert_eq!(render(&c.editor).pixels, render(&restored.editor).pixels);
            assert!(c.editor.undo());
            assert!(c.editor.elements().is_empty());
            assert!(c.editor.redo());
            c.selected = None;
        }

        // Toggle freehand curved leader ON via CALLOUT_CURVE button and draw >128 dense points
        refresh(&f.state);
        SendMessageW(
            property(&f, edit_properties::CALLOUT_CURVE),
            BM_CLICK,
            None,
            None,
        );
        dispatch_property(&f);
        assert!(f.state.canvas.borrow().tool_profiles.curved_callout);

        // Stage 1: quick click at (40, 120) -> default callout box
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(40, 120));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(40, 120));
        // Stage 2: draw freehand brush curve >128 points out to x=290 and back to (230, 135)
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(220, 135));
        for x in 221..=295 {
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(x, 135));
        }
        for x in (230..=294).rev() {
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(x, 135));
        }
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(230, 135));
        SetWindowTextW(GetFocus(), windows::core::w!("Freehand curve")).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        {
            let c = f.state.canvas.borrow();
            let dense = c.editor.elements().last().unwrap().text.as_ref().unwrap();
            assert_eq!(dense.callout(), Some(Point { x: 230., y: 135. }));
            assert_eq!(dense.curve().len(), 128);
            assert!(dense.curve().iter().any(|pt| pt.x >= 293.));
        }

        // Switch back to Plain Text peer tool (0x58): click creates free text, horizontal drag creates wrapped box
        desktop::context_menu::execute(hwnd, &f.state, 0x58).unwrap();
        refresh(&f.state);
        assert!(!f.state.canvas.borrow().tool_profiles.callout);

        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(24, 185));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(25, 185));
        SetWindowTextW(GetFocus(), windows::core::w!("Free single line")).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        assert!(f
            .state
            .canvas
            .borrow()
            .editor
            .elements()
            .last()
            .unwrap()
            .text
            .as_ref()
            .unwrap()
            .geometry()
            .is_none());

        f.state.canvas.borrow_mut().selected = None;
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(24, 165));
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(144, 195));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(144, 195));
        SetWindowTextW(GetFocus(), windows::core::w!("Dragged wrapped box")).unwrap();
        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        let boxed = f
            .state
            .canvas
            .borrow()
            .editor
            .elements()
            .last()
            .unwrap()
            .text
            .as_ref()
            .unwrap()
            .geometry()
            .expect("horizontal drag creates wrapped box");
        assert!((boxed.width() - 120.0).abs() < 0.01);
        assert!((boxed.padding() - 8.0).abs() < 0.01);
    });
}

#[test]
fn callout_inbox_click_omits_arrow_and_live_text_color_updates_cover_and_commit() {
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
                height: 220,
                pixels: [64, 72, 84, 255].repeat(320 * 220).into(),
            })
            .unwrap();
        desktop::context_menu::execute(hwnd, &f.state, desktop::tool_commands::CALLOUT).unwrap();
        refresh(&f.state);
        let dpi = GetDpiForWindow(hwnd) as f32;
        f.state.canvas.borrow_mut().viewport = crate::viewport::Viewport {
            origin: Point::default(),
            scale: 96. / dpi,
        };
        f.state.canvas.borrow_mut().software_renderer = true;

        let p = |x: i32, y: i32| Some(LPARAM(((y << 16) | x) as isize));

        // Stage 1: Drag box (60, 40) -> (200, 95)
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(60, 40));
        SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), p(200, 95));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(200, 95));

        // Stage 2: Aim outside first (16, 65), then click inside box interactive bounds (120, 65)
        SendMessageW(hwnd, WM_MOUSEMOVE, None, p(16, 65));
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, p(120, 65));
        SendMessageW(hwnd, WM_LBUTTONUP, None, p(120, 65));

        // Stage 3: Live inline editing is active; clicking secondary property bar must NOT close it
        let edit = GetFocus();
        let cover = GetWindow(edit, GW_CHILD).expect("DirectWrite cover over EDIT");
        let stroke_btn = property(&f, edit_properties::STROKE);
        assert!(
            !text_input::inline::before_message(
                hwnd,
                &f.state,
                &MSG {
                    hwnd: stroke_btn,
                    message: WM_LBUTTONDOWN,
                    ..Default::default()
                },
            ),
            "clicking secondary property bar must keep inline callout editor open"
        );
        assert!(f.state.inline_text.borrow().is_some());

        // Apply cyan text color (6, 182, 212) while editing in Stage 3 and verify live cover pixels + commit
        edit_properties::apply::rgba(
            &mut f.state.canvas.borrow_mut(),
            false,
            neuro_mini_ui::Rgba::rgb(6, 182, 212),
        );
        text_input::inline::sync_active(hwnd, &f.state);
        assert_eq!(GetFocus(), edit);
        SetWindowTextW(edit, windows::core::w!("████")).unwrap();

        let mut rc = RECT::default();
        GetClientRect(cover, &mut rc).unwrap();
        let dib = crate::software_dib::Bitmap::new(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: rc.right.max(1) as u32,
                height: rc.bottom.max(1) as u32,
            },
        )
        .unwrap();
        SendMessageW(
            cover,
            WM_PRINTCLIENT,
            Some(WPARAM(dib.dc().0 as usize)),
            Some(LPARAM(0x04)),
        );
        let mut raw = vec![0u8; (rc.right * rc.bottom * 4) as usize];
        dib.copy_into(&mut raw).unwrap();
        assert!(
            raw.chunks_exact(4)
                .any(|bgra| bgra[0] > 180 && bgra[1] > 150 && bgra[2] < 30),
            "live DirectWrite cover must paint cyan text pixels during Stage 3 editing"
        );

        text_input::inline::finish(hwnd, &f.state, true).unwrap();
        let c = f.state.canvas.borrow();
        let stroke = &c.editor.elements()[0];
        let text = stroke.text.as_ref().unwrap();
        assert_eq!(stroke.color, Color(6, 182, 212));
        assert_eq!(
            text.callout(),
            None,
            "clicking inside box interactive range must omit arrow and leader line"
        );
        assert!(text.curve().is_empty());
        assert_eq!(text.leader_color(), Some((Color(239, 68, 68), 1.0)));
    });
}
