//! Native dock messages and asynchronous pin publication on an isolated input desktop.
use super::*;
use crate::desktop::{clipboard, open_job, pin_palette_dock, workspace_window_fixture};
use otter_core::pin_palette_layout::Dock;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

unsafe fn fixture() -> Application {
    let instance = workspace_window_fixture::register();
    let image = crate::image_decode::Image {
        width: 96,
        height: 64,
        pixels: [0x30, 0x20, 0x10, 255].repeat(96 * 64).into(),
    };
    let owner =
        DocumentWindow::create(instance, State::new(Some(image), true).unwrap(), false).unwrap();
    Application::new(instance, owner)
}

unsafe fn popup(app: &Application) -> (HWND, Dock) {
    let d = &app.documents[0];
    let hwnd = d.window.0;
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    pin_palette_dock::toggle(hwnd, &d.state).unwrap();
    let popup = pin_palette_dock::wait_for_popup(hwnd, &d.state);
    let mut bounds = RECT::default();
    GetClientRect(popup, &mut bounds).unwrap();
    (popup, Dock::new(bounds.right, GetDpiForWindow(hwnd), 1))
}

unsafe fn message(popup: HWND, msg: u32, [l, t, r, b]: [i32; 4]) {
    let xy = ((t + (b - t) / 2) << 16) | (l + (r - l) / 2);
    SendMessageW(popup, msg, None, Some(LPARAM(xy as isize)));
}

unsafe fn click(popup: HWND, bounds: [i32; 4]) {
    message(popup, WM_LBUTTONDOWN, bounds);
    message(popup, WM_LBUTTONUP, bounds);
}

#[test]
fn pin_palette_native_click_requires_matching_press_and_delivers_css_and_card() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let mut app = fixture();
        let (popup, layout) = popup(&app);
        let source = &app.documents[0];
        let state = &source.state;
        let original = state.canvas.borrow().editor.style();
        let writes = clipboard::capture_extension_copy(|| {
            message(popup, WM_LBUTTONUP, layout.colors[0]);
            message(popup, WM_LBUTTONDOWN, layout.colors[0]);
            message(popup, WM_LBUTTONUP, layout.buttons[0]);
        });
        assert!(writes.is_empty());
        assert_eq!(state.canvas.borrow().editor.style(), original);
        assert!(state.capture_history.borrow().data.colors.is_empty());

        let writes = clipboard::capture_extension_copy(|| {
            click(popup, layout.colors[0]);
            click(popup, layout.buttons[0]);
        });
        let text = |i: usize| String::from_utf16(&writes[i][..writes[i].len() - 1]).unwrap();
        assert_eq!(writes.len(), 2);
        assert_eq!(text(0), "#102030");
        assert_eq!(text(1), ":root {\r\n  --otter-color-1: #102030;\r\n}");
        assert_eq!(state.capture_history.borrow().data.colors[0].hex, "#102030");
        assert_eq!(
            state.canvas.borrow().editor.style().color(),
            crate::stroke_style::Color(16, 32, 48)
        );

        click(popup, layout.buttons[1]);
        assert!(state.open_job.borrow().is_some());
        open_job::finish(source.window.0, state, true);
        assert!(state.new_pin.borrow().is_some());
        app.pending_windows(false).unwrap();
        assert_eq!(app.documents.len(), 2);
        let target = &app.documents[1];
        assert!(target.is_alive());
        assert!(app.workspace.contains(&target.state.unit_id));
        let canvas = target.state.canvas.borrow();
        assert!(canvas.pinned);
        let card = canvas.image.as_ref().unwrap();
        assert_eq!((card.width, card.height), (768, 302));
        let center = (130 * card.width as usize + 384) * 4;
        assert_eq!(&card.pixels[center..center + 4], &[0x30, 0x20, 0x10, 255]);
    });
}

#[test]
fn pin_palette_rechecks_source_before_registering_an_already_staged_card() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let mut app = fixture();
        let (popup, layout) = popup(&app);
        let source = &app.documents[0];
        click(popup, layout.buttons[1]);
        open_job::finish(source.window.0, &source.state, true);
        let pins = source
            .state
            .new_pin
            .take()
            .expect("card queued while current");
        let staged = std::cell::Cell::new(HWND::default());
        app.add_prepared_with(pins, false, |app, state, _, _| {
            let window = app.prepare_window(state, false)?;
            staged.set(window.window.0);
            let mut canvas = app.documents[0].state.canvas.borrow_mut();
            // Same dimensions, fresh storage: not the snapshot used by the card.
            canvas.image.as_mut().unwrap().pixels = [0, 0, 0, 255].repeat(96 * 64).into();
            Ok(window)
        })
        .unwrap();
        assert!(!staged.get().is_invalid());
        assert!(!IsWindow(Some(staged.get())).as_bool());
        assert_eq!(app.documents.len(), 1);
    });
}
