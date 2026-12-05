//! Click the real badge-mode control. Check both vector persistence and the
//! rendered pixels; a serial number with a changed caption is not a stamp.
use super::*;
use crate::{
    desktop::{self, export},
    viewport::Point,
};
#[test]
fn badge_property_click_places_resizes_and_round_trips_review_marks() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let f = Fixture::with_visibility(true);
        let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
        let mut masks = Vec::new();
        // Each row starts with the same blank canvas, but the creation profile
        // remembers the choice. Undo does not reset the mode or consume a number.
        for (step, glyph) in ["✓", "✗", "!", "?", "1"].into_iter().enumerate() {
            desktop::context_menu::execute(f.owner.0, &f.state, 0x4e).unwrap();
            refresh(&f.state);
            let button = property(&f, edit_properties::REVIEW_MARK);
            assert!(IsWindowVisible(button).as_bool());
            SendMessageW(button, BM_CLICK, None, None);
            dispatch_property(&f);
            let mut c = f.state.canvas.borrow_mut();
            c.viewport.origin = Point::default();
            c.viewport.scale = 1.;
            let center = Point { x: 32., y: 32. };
            assert!(c.pointer_down(center));
            let end = if step == 3 {
                Point { x: 53., y: 32. }
            } else {
                center
            };
            assert!(c.pointer_up(end));
            assert_eq!(c.editor.elements().len(), 1);
            assert_eq!(c.editor.serial_count(), u32::from(step == 4));
            let stroke = &c.editor.elements()[0];
            assert_eq!(stroke.text.as_ref().unwrap().content(), glyph);
            assert!(stroke.serial_arrow_tip.is_none());
            let radius = if step == 3 { 21. } else { 14. };
            assert_eq!(
                stroke.points,
                [
                    Point {
                        x: 32. - radius,
                        y: 32. - radius
                    },
                    Point {
                        x: 32. + radius,
                        y: 32. + radius
                    }
                ]
            );
            if step < 4 {
                let bytes =
                    crate::session_vector_write::encode(&c.editor, None, |_| unreachable!())
                        .unwrap();
                let raw =
                    serde_json::value::RawValue::from_string(String::from_utf8(bytes).unwrap())
                        .unwrap();
                let restored = crate::session_vectors::restore(Some(&raw)).unwrap();
                let model = &restored.editor.elements()[0];
                assert_eq!(model.text, stroke.text);
                assert_eq!(model.points, stroke.points);
                assert_eq!(model.color, stroke.color);
                let render = |editor: &crate::editor::Editor| {
                    let bytes = export::style::Snapshot::default()
                        .encoded_png(c.image.as_ref().unwrap(), editor, 1.)
                        .unwrap();
                    export::decode_png(bytes.to_vec())
                };
                let original = render(&c.editor);
                let replay = render(&restored.editor);
                assert_eq!(original.pixels.as_ref(), replay.pixels.as_ref());
                let mut interior = Vec::new();
                for y in 24..40 {
                    let start = (y * 64 + 24) * 4;
                    interior.extend_from_slice(&original.pixels[start..start + 16 * 4]);
                }
                assert!(interior.chunks_exact(4).any(|p| p != &interior[..4]));
                assert!(
                    !masks.contains(&interior),
                    "duplicate glyph render for {glyph}"
                );
                masks.push(interior);
            }
            assert!(c.editor.undo());
            assert!(c.editor.elements().is_empty());
            assert_eq!(c.editor.serial_count(), 0);
            assert!(c.editor.redo());
            assert_eq!(
                c.editor.elements()[0].text.as_ref().unwrap().content(),
                glyph
            );
            assert_eq!(c.editor.serial_count(), u32::from(step == 4));
            assert!(c.editor.undo());
        }
        // Corner clicks request the compact badge menu without advancing the cycle.
        desktop::context_menu::execute(f.owner.0, &f.state, 0x4e).unwrap();
        refresh(&f.state);
        let button = property(&f, edit_properties::REVIEW_MARK);
        let mut rc = RECT::default();
        GetClientRect(button, &mut rc).unwrap();
        let corner_lp = Some(LPARAM((((rc.bottom - 2) << 16) | (rc.right - 2)) as isize));
        let before_mark = f.state.canvas.borrow().tool_profiles.review_mark;
        SendMessageW(button, WM_LBUTTONDOWN, Some(WPARAM(1)), corner_lp);
        SendMessageW(button, WM_LBUTTONUP, Some(WPARAM(0)), corner_lp);
        assert!(edit_properties::badge::take_menu_request(f.panel.0));
        // Clear the queued BN_CLICKED by switching tool so modal menu isn't blocked in headless test.
        f.state.canvas.borrow_mut().select_tool(Tool::Brush);
        dispatch_property(&f);
        assert_eq!(
            f.state.canvas.borrow().tool_profiles.review_mark,
            before_mark
        );

        // A queued click belongs to its creation profile, not the next tool.
        desktop::context_menu::execute(f.owner.0, &f.state, 0x4e).unwrap();
        refresh(&f.state);
        let button = property(&f, edit_properties::REVIEW_MARK);
        SendMessageW(button, BM_CLICK, None, None);
        f.state.canvas.borrow_mut().select_tool(Tool::Brush);
        dispatch_property(&f);
        let c = f.state.canvas.borrow();
        assert_eq!(c.tool, Tool::Brush);
        assert!(c.editor.elements().is_empty());
        assert_eq!(c.editor.serial_count(), 0);
    })
}
