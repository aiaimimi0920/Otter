//! Actual close messages on isolated desktops: target image/border and endpoints are all invisible before the first destruction callback.
use super::*;
use crate::desktop::pin_window::{preview, stationary};

#[test]
fn closing_parked_pin_releases_preview_without_rendering_to_the_retiring_host() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = desktop::Apartment::new().unwrap();
        let mut app = app();
        let image = desktop::image::Image {
            width: 128,
            height: 96,
            pixels: [31, 77, 95, 255].repeat(128 * 96).into(),
        };
        let pixels = image.pixels.downgrade();
        let state = State::new(Some(image), true).unwrap();
        state.canvas.borrow_mut().software_renderer = true;
        app.add_state(state, false).unwrap();
        app.documents[1].show_content(SW_SHOWNOACTIVATE);
        app.sync_workspace_chrome(true);
        let doc = &app.documents[1];
        let host = doc.window.0;
        doc.state
            .canvas
            .borrow_mut()
            .select_tool(crate::editor::Tool::Pan);
        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        assert!(stationary::active(&doc.state) && preview::fresh(&doc.state));
        assert!(doc.state.error.borrow().is_none());
        let proxy = preview::handle(&doc.state).unwrap();
        preview::HANDOFF_VISIBILITY.take();
        SendMessageW(host, WM_CLOSE, None, None);
        assert_eq!(preview::HANDOFF_VISIBILITY.take(), None);
        assert!(!preview::active(&doc.state) && !IsWindow(Some(host)).as_bool());
        app.collect_closed();
        app.sync_workspace_chrome(true);
        assert_eq!(app.documents.len(), 1);
        assert!(!IsWindow(Some(proxy)).as_bool());
        assert!(pixels.upgrade().is_none());
        assert!(app.error.is_none(), "{:?}", app.error);
        app.shutdown();
    });
}

struct Probe {
    target: Vec<HWND>,
    other: Vec<HWND>,
    observed: Cell<bool>,
    partial: Cell<bool>,
}
unsafe extern "system" fn observe(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let probe = &*(data as *const Probe);
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if msg == WM_DESTROY || (msg == WM_WINDOWPOSCHANGED && !IsWindowVisible(hwnd).as_bool()) {
        probe.observed.set(true);
        probe.partial.set(
            probe.partial.get()
                || probe.target.iter().any(|h| IsWindowVisible(*h).as_bool())
                || probe.other.iter().any(|h| !IsWindowVisible(*h).as_bool()),
        );
    }
    result
}
#[test]
fn close_hides_target_frame_and_ports_before_destroy_without_blinking_other_pin() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let mut app = app();
        let state = State::new(
            Some(desktop::image::Image {
                width: 160,
                height: 120,
                pixels: [20, 80, 160, 255].repeat(160 * 120).into(),
            }),
            true,
        )
        .unwrap();
        app.add_state(state, false).unwrap();
        for (i, doc) in app.documents.iter().enumerate() {
            SetWindowPos(
                doc.window.0,
                None,
                240 + i as i32 * 400,
                180,
                160,
                120,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .unwrap();
        }
        app.sync_link_menus();
        app.sync_workspace_chrome(true);
        let host = app.documents[1].window.0;
        selection::observe(&app.documents[1].state.chrome, host, WM_LBUTTONDOWN);
        app.sync_workspace_chrome(true);
        // The former node drawer is retired. Observe the actual independent bottom popup.
        let state = &app.documents[1].state;
        assert!(!IsWindowVisible(state.tool_panel.get()).as_bool());
        desktop::pin_ai_spatial::toggle_panel(host, state).unwrap();
        let ai = state.pin_ai_spatial.borrow().panel.as_ref().unwrap().hwnd();
        let ui = &app.chrome.ui;
        let mut target = vec![host, border_handle(ui, 1), ai];
        let mut other = vec![app.documents[0].window.0, border_handle(ui, 0)];
        for (hwnd, endpoint, _) in ui.input_windows.borrow().iter() {
            if *endpoint == 1 {
                target.push(*hwnd);
            } else {
                other.push(*hwnd);
            }
        }
        assert_eq!((target.len(), other.len()), (5, 4));
        assert!(target
            .iter()
            .chain(&other)
            .all(|h| IsWindowVisible(*h).as_bool()));
        let probe = Probe {
            target,
            other,
            observed: Cell::new(false),
            partial: Cell::new(false),
        };
        SetWindowSubclass(host, Some(observe), 620, &probe as *const _ as usize).unwrap();
        SendMessageW(host, WM_CLOSE, None, None);
        assert!(probe.observed.get());
        assert!(
            !probe.partial.get(),
            "content destruction exposed an orphan frame or hid another pin"
        );
        assert!(!IsWindow(Some(host)).as_bool());
        assert!(probe.target.iter().all(|h| !IsWindowVisible(*h).as_bool()));
        app.shutdown();
    });
}
