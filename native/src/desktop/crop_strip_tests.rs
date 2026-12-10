//! Desktop host tests for borderless pure-image crop preview popup, pin window shrink/expand,
//! Undo/Redo restoration, and crop secondary bar icons & localized labels.
use super::*;
use crate::{
    desktop::{
        document_window::DocumentWindow, edit_properties::crop::Mode, image::Image,
        pin_settings_history, workspace_window_fixture, State,
    },
    pin_geometry::PinRect,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;

fn make_pin(x: i32, y: i32, width: u32, height: u32) -> DocumentWindow {
    let pixels = [0xFB, 0xF7, 0xF4, 0xFF]
        .repeat((width * height) as usize)
        .into();
    let state = State::new(
        Some(Image {
            width,
            height,
            pixels,
        }),
        true,
    )
    .unwrap();
    let rect = PinRect {
        x,
        y,
        width,
        height,
    };
    unsafe { DocumentWindow::create_at(workspace_window_fixture::register(), state, rect).unwrap() }
}

fn lparam(x: i32, y: i32) -> LPARAM {
    LPARAM(((x as u32 & 0xffff) | ((y as u32 & 0xffff) << 16)) as isize)
}

unsafe fn send(hwnd: HWND, msg: u32, wp: usize, lp: LPARAM) {
    SendMessageW(hwnd, msg, Some(WPARAM(wp)), Some(lp));
}

unsafe fn window_rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).unwrap();
    r
}

#[track_caller]
unsafe fn start_preview(doc: &DocumentWindow, message: u32) -> HWND {
    let (hwnd, state) = (doc.window.0, &doc.state);
    send(hwnd, WM_LBUTTONDOWN, 1, lparam(60, 20));
    send(hwnd, WM_MOUSEMOVE, 1, lparam(60, 50));
    state.crop_preview.borrow().as_ref().unwrap_or_else(|| {
        let canvas = state.canvas.borrow();
        panic!(
            "preview missing before/after {message:#x}: crop_mode={}, drag={}, capture={:?}, owner={hwnd:?}",
            canvas.crop_mode,
            canvas.crop_drag.is_some(),
            GetCapture()
        );
    }).hwnd()
}

fn enter_strip_cut(state: &State) {
    let mut c = state.canvas.borrow_mut();
    c.select_tool(crate::editor::Tool::Select);
    c.crop_mode = true;
    c.crop_strip.mode = Mode::StripCut;
}

fn layer_size(state: &State) -> (u32, u32) {
    state.canvas.borrow().editor.layers().unwrap().size
}

unsafe fn pump_crop_job(hwnd: HWND, state: &State) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state.crop_job.borrow().is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "strip crop job timed out"
        );
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn pure_image_preview_window_enforces_chrome_free_transparent_flip_and_teardown() {
    unsafe {
        let doc = make_pin(260, 120, 120, 100);
        let (hwnd, state) = (doc.window.0, &doc.state);
        enter_strip_cut(state);

        send(hwnd, WM_LBUTTONDOWN, 0, lparam(60, 20));
        // Below 4 px threshold: preview must remain hidden/uncreated.
        send(hwnd, WM_MOUSEMOVE, 0, lparam(60, 22));
        assert!(state.crop_preview.borrow().is_none());

        // Cross 4 px threshold (30 px horizontal strip cut -> 120x70 result).
        send(hwnd, WM_MOUSEMOVE, 0, lparam(60, 50));
        let preview_hwnd = state.crop_preview.borrow().as_ref().unwrap().hwnd();
        assert!(IsWindow(Some(preview_hwnd)).as_bool());
        assert!(IsWindowVisible(preview_hwnd).as_bool());

        // Verify chrome-free, mouse-transparent, non-activating popup styles.
        let ex_style = GetWindowLongW(preview_hwnd, GWL_EXSTYLE) as u32;
        let req_ex = WS_EX_TRANSPARENT.0
            | WS_EX_NOACTIVATE.0
            | WS_EX_LAYERED.0
            | WS_EX_TOOLWINDOW.0
            | WS_EX_TOPMOST.0;
        assert_eq!(ex_style & req_ex, req_ex);
        let style = GetWindowLongW(preview_hwnd, GWL_STYLE) as u32;
        assert_ne!(style & WS_POPUP.0, 0);
        assert_ne!(style & WS_DISABLED.0, 0);
        let mut affinity = 0;
        GetWindowDisplayAffinity(preview_hwnd, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        assert!(!GetPropW(preview_hwnd, windows::core::w!("NonRudeHWND")).is_invalid());
        assert_eq!(style & WS_CAPTION.0, 0);
        assert_eq!(GetWindowTextLengthW(preview_hwnd), 0);
        assert!(GetWindow(preview_hwnd, GW_CHILD).is_err());

        // Client area must equal exact scaled preview image dimensions (zero extra padding).
        let mut client = RECT::default();
        GetClientRect(preview_hwnd, &mut client).unwrap();
        let cut_win = window_rect(preview_hwnd);
        assert_eq!(client.right - client.left, cut_win.right - cut_win.left);
        assert_eq!(client.bottom - client.top, cut_win.bottom - cut_win.top);
        assert_eq!((client.right, client.bottom), (120, 70));

        // Orthogonal X jitter during Horizontal cut keeps identical (rect, op) and reuses HWND + DIB.
        send(hwnd, WM_MOUSEMOVE, 0, lparam(66, 50));
        assert_eq!(
            state.crop_preview.borrow().as_ref().unwrap().hwnd(),
            preview_hwnd
        );
        assert_eq!(window_rect(preview_hwnd), cut_win);

        // Holding Alt live-switches StripCut -> StripInsert (100 + 30 = 130 px height).
        send(hwnd, WM_SYSKEYDOWN, VK_MENU.0 as usize, LPARAM(0));
        let ins_win = window_rect(preview_hwnd);
        assert_eq!(ins_win.bottom - ins_win.top, 130);
        send(hwnd, WM_SYSKEYUP, VK_MENU.0 as usize, LPARAM(0));
        let cut_again = window_rect(preview_hwnd);
        assert_eq!(cut_again.bottom - cut_again.top, 70);

        // Near simulated right monitor edge (< 96 DIP available on right): flips to left of pin by 12 DIP.
        let pin_rc = window_rect(hwnd);
        let dpi = GetDpiForWindow(hwnd).max(96);
        let gap = ((12 * dpi as i32) + 48) / 96;
        let tight = RECT {
            left: 0,
            top: 0,
            right: pin_rc.right + 40,
            bottom: 800,
        };
        preview::sync_in_work_rect(hwnd, state, tight);
        assert_eq!(pin_rc.left - window_rect(preview_hwnd).right, gap);

        // Pressing Esc destroys preview HWND immediately with zero handle leak.
        send(hwnd, WM_SYSKEYDOWN, VK_ESCAPE.0 as usize, LPARAM(0));
        assert!(state.crop_preview.borrow().is_none());
        assert!(!IsWindow(Some(preview_hwnd)).as_bool());

        // Right-click during drag also cancels and destroys preview immediately.
        state.canvas.borrow_mut().crop_mode = true;
        send(hwnd, WM_LBUTTONDOWN, 0, lparam(60, 20));
        send(hwnd, WM_MOUSEMOVE, 0, lparam(60, 50));
        let preview2 = state.crop_preview.borrow().as_ref().unwrap().hwnd();
        assert!(IsWindow(Some(preview2)).as_bool());
        send(hwnd, WM_RBUTTONDOWN, 0, lparam(60, 50));
        assert!(state.crop_preview.borrow().is_none());
        assert!(!IsWindow(Some(preview2)).as_bool());
        assert!(state.canvas.borrow().crop_drag.is_none());
    }
}

#[test]
fn host_cancel_messages_destroy_strip_preview_and_allow_next_drag() {
    unsafe {
        for msg in [
            WM_KILLFOCUS,
            WM_CAPTURECHANGED,
            WM_CANCELMODE,
            WM_DPICHANGED,
        ] {
            let doc = make_pin(260, 120, 120, 100);
            let (hwnd, state) = (doc.window.0, &doc.state);
            enter_strip_cut(state);
            let revision = state.canvas.borrow().editor.revision();
            let popup = start_preview(&doc, msg);
            assert_eq!(GetCapture(), hwnd, "message={msg:#x}");
            match msg {
                WM_CAPTURECHANGED => ReleaseCapture().unwrap(),
                WM_DPICHANGED => {
                    let rect = window_rect(hwnd);
                    let dpi = GetDpiForWindow(hwnd) as usize;
                    send(
                        hwnd,
                        msg,
                        dpi | (dpi << 16),
                        LPARAM(&rect as *const RECT as isize),
                    );
                }
                _ => send(hwnd, msg, 0, LPARAM(0)),
            }
            assert!(!IsWindow(Some(popup)).as_bool(), "message={msg:#x}");
            assert!(state.crop_preview.borrow().is_none(), "message={msg:#x}");
            assert_ne!(GetCapture(), hwnd, "message={msg:#x}");
            let canvas = state.canvas.borrow();
            assert!(canvas.crop_drag.is_none(), "message={msg:#x}");
            assert_eq!(canvas.editor.revision(), revision, "message={msg:#x}");
            drop(canvas);
            let popup = start_preview(&doc, msg);
            drop(doc);
            assert!(!IsWindow(Some(popup)).as_bool(), "message={msg:#x}");
        }
    }
}

#[test]
fn strip_cut_shrinks_pin_window_height_and_undo_restores_exact_geometry() {
    unsafe {
        let doc = make_pin(100, 100, 100, 80);
        let (hwnd, state) = (doc.window.0, &doc.state);
        let before = window_rect(hwnd);
        assert_eq!(
            (before.right - before.left, before.bottom - before.top),
            (100, 80)
        );

        enter_strip_cut(state);
        // Pull down along Y [20 -> 62] to lock Horizontal strip axis, then pull back to Y=40 while X drifts +36 px (|dx|=36 > |dy|=20):
        // permanent kinematic lock must still cut 20 px height [20..40), never flipping to X-axis!
        send(hwnd, WM_LBUTTONDOWN, 0, lparam(50, 20));
        send(hwnd, WM_MOUSEMOVE, 0, lparam(52, 62));
        send(hwnd, WM_MOUSEMOVE, 0, lparam(86, 40));
        let preview_hwnd = state.crop_preview.borrow().as_ref().unwrap().hwnd();
        send(hwnd, WM_LBUTTONUP, 0, lparam(86, 40));
        assert!(state.crop_preview.borrow().is_none());
        assert!(!IsWindow(Some(preview_hwnd)).as_bool());

        pump_crop_job(hwnd, state);
        let after = window_rect(hwnd);
        assert_eq!((after.left, after.top), (before.left, before.top));
        assert_eq!(
            (after.right - after.left, after.bottom - after.top),
            (100, 60)
        );
        assert_eq!(layer_size(state), (100, 60));

        // Undo restores original 100x80 document and exact pin window height.
        assert!(pin_settings_history::step(hwnd, state, false).unwrap());
        super::super::crop_window::sync(hwnd, state).unwrap();
        assert_eq!(window_rect(hwnd), before);
        assert_eq!(layer_size(state), (100, 80));

        // Redo returns precisely to 100x60.
        assert!(pin_settings_history::step(hwnd, state, true).unwrap());
        super::super::crop_window::sync(hwnd, state).unwrap();
        assert_eq!(window_rect(hwnd), after);
    }
}

#[test]
fn queued_lbuttonup_stops_mousemove_coalescing_before_post_release_drift() {
    unsafe {
        let doc = make_pin(120, 120, 100, 80);
        let (hwnd, state) = (doc.window.0, &doc.state);
        enter_strip_cut(state);
        send(hwnd, WM_LBUTTONDOWN, 0, lparam(50, 20));
        PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(1), lparam(50, 60)).unwrap();
        PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), lparam(50, 60)).unwrap();
        PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), lparam(50, 75)).unwrap();
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        pump_crop_job(hwnd, state);
        assert_eq!(layer_size(state), (100, 40));
    }
}
