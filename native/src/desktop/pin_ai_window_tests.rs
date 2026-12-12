//! Real HWNDs on a private non-input desktop. No gateway, physical mouse
//! input, machine-wide hooks or document publishing are involved.
use super::super::DocumentWindow;
use super::*;
use crate::{
    desktop::{workspace_window_fixture, Apartment, Window},
    pin_geometry::PinRect,
};
use windows::{
    core::w,
    Win32::{
        Graphics::Gdi::{ClientToScreen, ScreenToClient},
        UI::Input::KeyboardAndMouse::GetCapture,
    },
};

struct Fixture(Application);
impl Drop for Fixture {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

fn image(color: u8) -> Image {
    Image {
        width: 96,
        height: 72,
        pixels: [color, 12, 9, 255].repeat(96 * 72).into(),
    }
}

unsafe fn fixture() -> Fixture {
    let instance = workspace_window_fixture::register();
    let frame = PinRect {
        x: 48,
        y: 64,
        width: 96,
        height: 72,
    };
    let pin = |color| State::new(Some(image(color)), true).unwrap();
    let first = DocumentWindow::create_at(instance, pin(20), frame).unwrap();
    let mut scene = Fixture(Application::new(instance, first));
    let app = &mut scene.0;
    for (x, color, member) in [(240, 40, true), (420, 60, false)] {
        let doc = app
            .prepare_window_at(pin(color), false, PinRect { x, ..frame })
            .unwrap();
        if member {
            app.workspace
                .add_units([doc.state.unit_id.clone()])
                .unwrap();
        }
        app.documents.push(doc);
    }
    app.sync_capture_windows();
    for doc in &app.documents {
        doc.show_content(SW_SHOWNOACTIVATE);
        assert!(IsWindowVisible(doc.window.0).as_bool());
    }
    scene
}

unsafe fn popup(owner: HWND) -> Window {
    let window = Window(
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_POPUP | WS_VISIBLE,
            160,
            240,
            120,
            80,
            Some(owner),
            None,
            None,
            None,
        )
        .unwrap(),
    );
    SetWindowDisplayAffinity(window.0, WDA_EXCLUDEFROMCAPTURE).unwrap();
    window
}

#[test]
fn picker_routes_one_click_only_to_visible_workspace_members_and_releases_capture() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let scene = fixture();
        let app = &scene.0;
        let main = app.documents[0].window.0;
        let target = &app.documents[1];
        let pins = catalog(app, main).unwrap();
        assert_eq!(
            pins.iter().map(|p| p.hwnd).collect::<Vec<_>>(),
            [main, target.window.0]
        );
        let dialog = popup(main);
        let picker = pick::Picker::default();
        let mut point = POINT { x: 37, y: 28 };
        assert!(ClientToScreen(target.window.0, &mut point).as_bool());
        assert_eq!(WindowFromPoint(point), target.window.0);
        assert!(ScreenToClient(dialog.0, &mut point).as_bool());
        let lp = LPARAM(((point.x as u16 as u32) | ((point.y as u16 as u32) << 16)) as isize);
        let send = |msg| SendMessageW(dialog.0, msg, Some(WPARAM(0)), Some(lp));
        assert!(picker.begin(dialog.0));
        send(WM_LBUTTONDOWN);
        assert_eq!(picker.take(), None);
        send(WM_LBUTTONUP);
        assert_eq!(picker.take(), Some(Some(target.window.0)));
        assert_eq!(picker.take(), None);
        assert!(GetCapture().is_invalid());
        assert!(picker.begin(dialog.0));
        send(WM_CANCELMODE);
        assert_eq!(picker.take(), Some(None));
        assert!(GetCapture().is_invalid());
        let evidence = Source::capture_document(&target.state).unwrap().1;
        let _ = ShowWindow(target.window.0, SW_HIDE);
        assert!(!pins[1].current(&evidence, target.state.force_redaction()));
        assert_eq!(catalog(app, main).unwrap().len(), 1);
        assert!(catalog(app, target.window.0).is_none());
    });
}

#[test]
fn preview_blinks_in_place_without_document_writes_and_stale_reference_drops_all_pixels() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let scene = fixture();
        let app = &scene.0;
        let main = &app.documents[0];
        let pin = main.window.0;
        let target = &app.documents[1];
        let private = main.state.force_redaction();
        let pins = catalog(app, pin).unwrap();
        let selected = pins
            .iter()
            .enumerate()
            .map(|(i, p)| (i, Source::capture_document(p.state).unwrap().1))
            .collect();
        let _guard = file_dialog::Guard::begin(&main.state.file_dialog).unwrap();
        let dialog = popup(pin);
        let stamp = main.state.canvas.borrow().editor.document_stamp();
        let original = main.state.canvas.borrow().editor.history_state();
        let candidate = Candidate {
            kind: Kind::Mask,
            size: (96, 72),
            images: vec![image(90).pixels],
            new_pin: false,
        };
        let raw = candidate.images[0].downgrade();
        let stop = Arc::new(Cancel::new());
        let result = preview::results(&candidate, &stop).unwrap();
        let composite = result.full.pixels.downgrade();
        let thumb = result.thumbnails[0].pixels.downgrade();
        let overlay = overlay::Overlay::new(pin, dialog.0, result.full).unwrap();
        let h = overlay.hwnd().unwrap();
        assert!(overlay::protected(h) && IsWindowVisible(h).as_bool());
        let mut rect = RECT::default();
        GetWindowRect(h, &mut rect).unwrap();
        let mut origin = POINT::default();
        assert!(ClientToScreen(pin, &mut origin).as_bool());
        assert_eq!((rect.left, rect.top), (origin.x, origin.y));
        assert_eq!((rect.right - rect.left, rect.bottom - rect.top), (96, 72));
        let mut adopted = None;
        let mut panel = Dialog {
            pins,
            selected,
            private,
            available: Vec::new(),
            picker: Default::default(),
            workspace: &|| true,
            mask: None,
            job: None,
            recheck: None,
            cancel: stop.clone(),
            target: None,
            pictures: Vec::new(),
            modes: Vec::new(),
            mode: Some(Kind::Mask),
            prompt: Zeroizing::new(String::new()),
            phase: Phase::Preview,
            reviewed: review::Consent::default(),
            view: 1,
            previews: result.thumbnails,
            overlay: Some(overlay),
            blink: None,
            candidate: Some(candidate),
            adopted: &mut adopted,
        };
        assert!(panel.current());
        for expected in [false, true, false, true] {
            panel.blink = Some(Instant::now() - Duration::from_secs(1));
            assert!(panel.current() && overlay::protected(dialog.0));
            ui::Panel::tick(&mut panel, dialog.0);
            assert!(panel.phase == Phase::Preview && !stop.is_stopped(),
                "comparison invalidated at visible={expected}, view={}, owner={}, dialog={}, overlay={}",
                panel.view, panel.current(), overlay::protected(dialog.0), IsWindow(Some(h)).as_bool());
            assert_eq!(IsWindowVisible(h).as_bool(), expected);
            assert_eq!(panel.view, usize::from(expected));
            if expected {
                assert!(overlay::protected(h));
            }
            let canvas = main.state.canvas.borrow();
            assert!(stamp.matches(&canvas.editor));
            assert_eq!(canvas.editor.history_state(), original);
            assert_eq!(canvas.image.as_ref().unwrap().pixels, image(20).pixels);
        }
        let _ = ShowWindow(target.window.0, SW_HIDE);
        ui::Panel::tick(&mut panel, dialog.0);
        assert!(panel.phase == Phase::Failed && stop.is_stopped());
        assert!(!IsWindow(Some(h)).as_bool());
        assert!(panel.candidate.is_none() && panel.previews.is_empty() && panel.overlay.is_none());
        assert!([composite, thumb, raw]
            .iter()
            .all(|lease| lease.upgrade().is_none()));
        drop(panel);
        assert!(adopted.is_none());
        assert!(stamp.matches(&main.state.canvas.borrow().editor));
        assert_eq!(main.state.canvas.borrow().editor.history_state(), original);
    });
}
