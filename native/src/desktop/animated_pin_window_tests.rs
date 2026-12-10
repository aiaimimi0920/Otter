//! Actual window dispatch, without access to the user's desktop or clipboard.
use super::*;
use crate::desktop::{self, open_image::PreparedDocument};
#[path = "animated_pin_pipeline_tests.rs"]
mod pipeline;
#[path = "animated_pin_safety_tests.rs"]
mod safety;

fn document() -> PreparedDocument {
    let mut bytes = vec![];
    let mut encoder = png::Encoder::new(&mut bytes, 32, 24);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(4, 0).unwrap();
    {
        let mut png = encoder.write_header().unwrap();
        png.set_frame_delay(1, 1).unwrap();
        for value in [11, 22, 33, 44] {
            png.write_image_data(&[value, 1, 2, 255].repeat(32 * 24))
                .unwrap();
        }
        png.finish().unwrap();
    }
    let seq = otter_media::anim_sequence::Sequence::decode(
        bytes.into_boxed_slice().into_vec().into(),
        &|| false,
    )
    .unwrap()
    .unwrap();
    let image = desktop::image::Image {
        width: 32,
        height: 24,
        pixels: seq.first().pixels,
    };
    let mut doc = PreparedDocument::from_image(image, false).unwrap();
    doc.animation = Some(seq);
    doc
}

unsafe fn key(f: &Fixture, key: VIRTUAL_KEY) {
    SendMessageW(
        f.owner.0,
        WM_KEYDOWN,
        Some(WPARAM(key.0 as usize)),
        Some(LPARAM(1)),
    );
}

fn expect(f: &Fixture, index: usize, armed: bool) {
    let slot = f.state.anim_pin.borrow();
    let session = slot.as_ref().unwrap();
    assert_eq!(session.timer_armed(), armed);
    assert_eq!(session.control.index, index);
    let canvas = f.state.canvas.borrow();
    assert_eq!(
        canvas.image.as_ref().unwrap().pixels[2],
        11 * (index as u8 + 1)
    );
    assert_eq!(canvas.editor.history_state(), (false, false));
}

#[test]
fn animated_pin_keyboard_stepping_and_edit_autopause() {
    desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let _keys = Keys::held(&[]);
        let fixture = Fixture::with_state(State::from_prepared(document()).unwrap());
        let hwnd = fixture.owner.0;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        expect(&fixture, 0, true);
        assert!(desktop::pin_anim_extract::untouched(&fixture.state).is_some());
        key(&fixture, VK_SPACE);
        expect(&fixture, 0, false);
        assert!(desktop::pin_anim_extract::untouched(&fixture.state).is_none());
        key(&fixture, VK_LEFT);
        expect(&fixture, 3, false);
        key(&fixture, VK_RIGHT);
        expect(&fixture, 0, false);
        key(&fixture, VK_END);
        expect(&fixture, 3, false);
        let (_, editor) =
            desktop::display_snapshot::capture(&fixture.state.canvas.borrow(), None).unwrap();
        assert_eq!(&editor.layers().unwrap().base[..4], &[2, 1, 44, 255]);
        {
            let _extract = Keys::held(&[VK_CONTROL, VK_SHIFT]);
            key(&fixture, VIRTUAL_KEY(0x44));
        }
        assert!(fixture.state.open_job.borrow().is_some());
        desktop::open_job::finish(hwnd, &fixture.state, true);
        let derived = fixture.state.new_pin.take().unwrap();
        assert_eq!(derived.len(), 1);
        assert_eq!(derived[0].frame_name.as_deref(), Some("Frame_04"));
        assert!(derived[0].animation.is_none());
        assert_eq!(&*derived[0].image.pixels, &*editor.layers().unwrap().base);
        assert!(
            derived[0].paste_origin.is_some(),
            "adjacent HWND origin, not clipboard cascade"
        );
        assert!(derived[0].placement.is_none());

        key(&fixture, VK_SPACE);
        expect(&fixture, 3, true);
        let _ = ShowWindow(hwnd, SW_HIDE);
        expect(&fixture, 3, false);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        expect(&fixture, 3, true);
        fixture.state.canvas.borrow_mut().tool = Tool::Arrow;
        SendMessageW(hwnd, WM_NULL, None, None);
        expect(&fixture, 3, false);
        key(&fixture, VK_HOME);
        expect(&fixture, 0, false);

        let mut canvas = fixture.state.canvas.borrow_mut();
        let rotate = canvas
            .editor
            .prepare_rotate90(crate::raster_rotate90::Turn90::Clockwise, |_| {
                panic!("test contains no text")
            })
            .unwrap()
            .unwrap()
            .compute(|| false)
            .unwrap();
        assert!(canvas.editor.commit_rotate90(rotate).unwrap());
        drop(canvas);
        SendMessageW(hwnd, WM_NULL, None, None);
        assert!(fixture.state.anim_pin.borrow().is_none());
        key(&fixture, VK_RIGHT);
        let canvas = fixture.state.canvas.borrow();
        assert!(canvas.editor.history_state().0);
        assert_eq!(&canvas.editor.layers().unwrap().base[..4], &[2, 1, 11, 255]);
    });
}

#[test]
fn animated_pin_copy_publishes_original_or_flat_formats_by_play_state() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use desktop::copy_job::{self, contention_tests as board};
        let _apartment = Apartment::new().unwrap();
        let _board = board::isolated_board_guard();
        let doc = document();
        let mut original = Vec::new();
        doc.animation
            .as_ref()
            .unwrap()
            .original()
            .write_to(&mut original, &|| false)
            .unwrap();
        let fixture = Fixture::with_state(State::from_prepared(doc).unwrap());
        let hwnd = fixture.owner.0;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let copy = || {
            let _ctrl = Keys::held(&[VK_CONTROL]);
            key(&fixture, VIRTUAL_KEY(0x43));
            board::finish_preparation(&fixture.state);
            SendMessageW(hwnd, WM_TIMER, Some(WPARAM(copy_job::TIMER)), None);
        };
        copy();
        board::expect_animation_formats(1, [2, 1, 11, 255], Some(&original));
        key(&fixture, VK_SPACE);
        key(&fixture, VK_RIGHT);
        copy();
        board::expect_animation_formats(2, [2, 1, 22, 255], None);
    });
}
