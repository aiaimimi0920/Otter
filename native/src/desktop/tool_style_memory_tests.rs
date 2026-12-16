//! End-to-end regression coverage for last-used Pin sub-control style memory across tool switches,
//! newly created/existing Pins, settings persistence, and selected-object isolation.
use crate::{
    app_settings_document::Document,
    desktop::{
        application::Application,
        document_window::DocumentWindow,
        edit_properties::{apply, finish_for_test as finish, FILL, STROKE, WIDTH},
        State,
    },
    editor::Tool,
    stroke_style::{Color, StrokeStyle},
    viewport::Point,
};

#[test]
fn rectangle_blue_stroke_purple_fill_persists_across_switches_pins_and_restart_without_selection_leak(
) {
    unsafe {
        let instance = crate::desktop::workspace_window_fixture::register();
        let make_pin = || {
            let state = State::new(
                Some(crate::image_decode::Image {
                    width: 64,
                    height: 64,
                    pixels: vec![255; 64 * 64 * 4].into(),
                }),
                true,
            )
            .unwrap();
            DocumentWindow::create(instance, state, false).unwrap()
        };
        let pin_a = make_pin();
        let mut app = Application::new(instance, pin_a);
        // Pre-existing second Pin open on desktop before the style edit.
        let pin_c_state = app.bind_window_state(
            State::new(
                Some(crate::image_decode::Image {
                    width: 64,
                    height: 64,
                    pixels: vec![255; 64 * 64 * 4].into(),
                }),
                true,
            )
            .unwrap(),
        );
        let pin_c = DocumentWindow::create(instance, pin_c_state, false).unwrap();
        app.documents.push(pin_c);

        let hwnd_a = app.documents[0].window.0;
        // 1. Select Rectangle in Pin A and choose Blue stroke + Purple fill.
        crate::desktop::context_menu::execute(hwnd_a, &app.documents[0].state, 0x52).unwrap();
        {
            let mut c = app.documents[0].state.canvas.borrow_mut();
            assert_eq!(c.tool, Tool::Rectangle);
            apply::rgba(
                &mut c,
                false,
                neuro_mini_ui::Rgba {
                    r: 37,
                    g: 99,
                    b: 235,
                    a: 255,
                },
            );
            apply::rgba(
                &mut c,
                true,
                neuro_mini_ui::Rgba {
                    r: 147,
                    g: 51,
                    b: 234,
                    a: 255,
                },
            );
            apply::value(&mut c, WIDTH, Some("6")).unwrap();
        }
        finish(hwnd_a, &app.documents[0].state, FILL).unwrap();

        // 2. Switch to Brush, then back to Rectangle in Pin A: must keep Blue stroke + Purple fill!
        crate::desktop::context_menu::execute(hwnd_a, &app.documents[0].state, 0x42).unwrap();
        crate::desktop::context_menu::execute(hwnd_a, &app.documents[0].state, 0x52).unwrap();
        {
            let c = app.documents[0].state.canvas.borrow();
            assert_eq!(c.editor.style().color(), Color(37, 99, 235));
            assert_eq!(c.editor.style().fill(), Some(Color(147, 51, 234)));
            assert_eq!(c.editor.style().width(), 6.0);
        }

        // 3. Draw a Line, enter Select mode, select that Line, and recolor that selected Line to Green:
        // must NOT clobber Line or Rectangle creation defaults!
        crate::desktop::context_menu::execute(hwnd_a, &app.documents[0].state, 0x4c).unwrap();
        {
            let mut c = app.documents[0].state.canvas.borrow_mut();
            c.editor
                .begin(Tool::Line, Point { x: 4.0, y: 4.0 })
                .unwrap();
            c.editor.extend(Point { x: 28.0, y: 18.0 }).unwrap();
            assert!(c.editor.commit());
            c.select_tool(Tool::Select);
            c.selected = Some((0, c.editor.revision()));
            apply::rgba(
                &mut c,
                false,
                neuro_mini_ui::Rgba {
                    r: 16,
                    g: 185,
                    b: 129,
                    a: 255,
                },
            );
        }
        finish(hwnd_a, &app.documents[0].state, STROKE).unwrap();
        assert_eq!(
            app.documents[0].state.canvas.borrow().editor.elements()[0]
                .style()
                .color(),
            Color(16, 185, 129)
        );

        // 4. Pre-existing Pin C activates Rectangle: immediately gets Blue stroke + Purple fill!
        let hwnd_c = app.documents[1].window.0;
        crate::desktop::context_menu::execute(hwnd_c, &app.documents[1].state, 0x52).unwrap();
        {
            let c = app.documents[1].state.canvas.borrow();
            assert_eq!(c.editor.style().color(), Color(37, 99, 235));
            assert_eq!(c.editor.style().fill(), Some(Color(147, 51, 234)));
            assert_eq!(c.editor.style().width(), 6.0);
        }

        // 5. Newly created Pin B bound to Application also starts with Blue stroke + Purple fill!
        let pin_b_state = app.bind_window_state(
            State::new(
                Some(crate::image_decode::Image {
                    width: 64,
                    height: 64,
                    pixels: vec![255; 64 * 64 * 4].into(),
                }),
                true,
            )
            .unwrap(),
        );
        {
            let mut c = pin_b_state.canvas.borrow_mut();
            c.select_tool(Tool::Rectangle);
            assert_eq!(c.editor.style().color(), Color(37, 99, 235));
            assert_eq!(c.editor.style().fill(), Some(Color(147, 51, 234)));
            assert_eq!(c.editor.style().width(), 6.0);
        }

        // 6. Simulate app restart via Document::encode -> Document::decode -> install_startup_tool_profiles.
        let saved_profiles = {
            let c = pin_b_state.canvas.borrow();
            otter_runtime::tool_profiles::SavedToolProfiles::capture(
                &c.tool_profiles,
                c.erase_annotations_only,
                c.editor.spotlight_percent(),
            )
        };
        let mut doc = Document::default();
        doc.set_last_tool_profiles(&saved_profiles).unwrap();
        let reopened = Document::decode(&doc.encode().unwrap()).unwrap();

        let restarted_pin = State::new(None, true).unwrap();
        restarted_pin
            .appearance
            .install_startup_tool_profiles(&reopened);
        restarted_pin
            .appearance
            .sync_to_canvas(&mut restarted_pin.canvas.borrow_mut());
        {
            let mut c = restarted_pin.canvas.borrow_mut();
            c.select_tool(Tool::Rectangle);
            assert_eq!(c.editor.style().color(), Color(37, 99, 235));
            assert_eq!(c.editor.style().fill(), Some(Color(147, 51, 234)));
            assert_eq!(c.editor.style().width(), 6.0);
            // Default red stroke on untouched Line tool is still preserved!
            c.select_tool(Tool::Line);
            assert_eq!(c.editor.style().color(), StrokeStyle::default().color());
        }
        app.shutdown();
    }
}
