//! Host contract tests for unified Region crop/expand (8-handle inward `CropView` vs outward
//! `ReframePlan` + desktop ghost + 12 DIP pure-image preview) and left Pin Settings 90-deg rotation.
use super::*;
use crate::desktop::{
    context_menu,
    document_window::DocumentWindow,
    edit_properties::crop::Mode,
    edit_properties::{self, CROP_FILL_MODE, CROP_SEAM_HINT},
    image::Image,
    pin_settings, pin_settings_history, rotate_input,
    tool_panel::strip::catalog,
    workspace_window_fixture, State,
};
use crate::pin_geometry::PinRect;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

fn make_pin(x: i32, y: i32, width: u32, height: u32) -> DocumentWindow {
    let pixels = [220, 230, 240, 255]
        .repeat((width * height) as usize)
        .into();
    let img = Image {
        width,
        height,
        pixels,
    };
    let state = State::new(Some(img), true).unwrap();
    let rect = PinRect {
        x,
        y,
        width,
        height,
    };
    unsafe { DocumentWindow::create_at(workspace_window_fixture::register(), state, rect).unwrap() }
}

fn layer_sz(state: &State) -> (u32, u32) {
    state.canvas.borrow().editor.layers().unwrap().size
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

unsafe fn win_size(hwnd: HWND) -> (i32, i32) {
    let r = window_rect(hwnd);
    (r.right - r.left, r.bottom - r.top)
}

unsafe fn pump_jobs(hwnd: HWND, state: &State) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while state.crop_job.borrow().is_some() || state.flip_job.borrow().is_busy() {
        assert!(std::time::Instant::now() < deadline, "worker job timed out");
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn ui_ownership_places_rotate90_only_in_pin_settings_and_orientation_menu_never_in_crop() {
    let doc = make_pin(200, 160, 200, 100);
    let state = &doc.state;

    // 1. Crop primary dropdown strictly retains [Region(START), StripCut, StripInsert] — zero rotation items
    assert_eq!(
        catalog::choices(catalog::CROP),
        &[START, STRIP_CUT, STRIP_INSERT]
    );

    // 2. Crop secondary bar across all 3 modes contains only fill/seam controls — zero rotation buttons
    {
        let mut c = state.canvas.borrow_mut();
        c.crop_mode = true;
        for (mode, expected) in [
            (Mode::Rect, vec![CROP_FILL_MODE]),
            (Mode::StripCut, vec![CROP_SEAM_HINT]),
            (Mode::StripInsert, vec![CROP_FILL_MODE]),
        ] {
            c.crop_strip.mode = mode;
            let ids: Vec<u16> = edit_properties::fields::fields_for(&c, HWND::default())
                .into_iter()
                .map(|f| f.id)
                .collect();
            assert_eq!(ids, expected);
        }
    }

    // 3. Pin Settings hosts [FLIP_X, FLIP_Y, ROTATE_CCW, ROTATE_CW] and blocks all 4 when pin_locked;
    //    production pin context menu excludes crowding crop/rotate editing buttons.
    unsafe {
        let menu = context_menu::build(state).unwrap();
        let ids: Vec<u32> = (0..GetMenuItemCount(Some(menu.0)))
            .map(|i| GetMenuItemID(menu.0, i))
            .collect();
        assert!(!ids.contains(&(START as u32)) && !ids.contains(&(rotate_input::CW as u32)));
        let rev = state.canvas.borrow().editor.revision();
        state.pin_locked.set(true);
        rotate_input::execute_setting(doc.window.0, state, pin_settings::FLIP_X);
        rotate_input::execute_setting(doc.window.0, state, pin_settings::ROTATE_CW);
        assert!(!state.flip_job.borrow().is_busy());
        assert_eq!(state.canvas.borrow().editor.revision(), rev);
        state.pin_locked.set(false);
    }
}

#[test]
fn region_handles_route_inward_to_crop_view_and_outward_to_reframe_with_ghost_and_preview() {
    unsafe {
        let doc = make_pin(320, 180, 200, 100);
        let (hwnd, state) = (doc.window.0, &doc.state);
        let initial = window_rect(hwnd);
        command(hwnd, state, START);
        assert!(state.canvas.borrow().crop_mode);
        assert_eq!(state.canvas.borrow().crop_strip.mode, Mode::Rect);

        // Gesture A: Inward push on Left midpoint handle (0, 50) -> (40, 50) commits non-destructive CropView
        send(hwnd, WM_LBUTTONDOWN, 0, lparam(0, 50));
        send(hwnd, WM_MOUSEMOVE, 0, lparam(40, 50));
        assert!(state.crop_ghost.borrow().is_none());
        assert_eq!(
            win_size(state.crop_preview.borrow().as_ref().unwrap().hwnd()),
            (160, 100)
        );
        send(hwnd, WM_LBUTTONUP, 0, lparam(40, 50));
        pump_jobs(hwnd, state);
        assert!(state.canvas.borrow().editor.crop_view().is_some());
        assert_eq!(window_rect(hwnd).left, initial.left + 40);

        // Reset crop (0x102F) remains 100% compatible with inward CropView
        command(hwnd, state, RESET);
        pump_jobs(hwnd, state);
        assert!(state.canvas.borrow().editor.crop_view().is_none());
        assert_eq!(window_rect(hwnd), initial);

        // Gesture B: Off-center handle grab (3, 50) -> (3, 58) causes zero horizontal edge jump;
        // pulling outward (-60, 50) keeps Ghost visible even if monitor has zero side-preview slot!
        command(hwnd, state, START);
        send(hwnd, WM_LBUTTONDOWN, 0, lparam(3, 50));
        send(hwnd, WM_MOUSEMOVE, 0, lparam(3, 58));
        assert!(expand_paint::active_reframe(&state.canvas.borrow()).is_none());
        send(hwnd, WM_MOUSEMOVE, 0, lparam(-57, 50));
        let ghost_hwnd = state.crop_ghost.borrow().as_ref().unwrap().hwnd();
        let preview_hwnd = state.crop_preview.borrow().as_ref().unwrap().hwnd();
        assert!(IsWindowVisible(ghost_hwnd).as_bool() && IsWindowVisible(preview_hwnd).as_bool());
        preview::sync_in_work_rect(hwnd, state, initial);
        assert!(state.crop_preview.borrow().is_none() && IsWindowVisible(ghost_hwnd).as_bool());
        preview::sync(hwnd, state);
        let preview_hwnd = state.crop_preview.borrow().as_ref().unwrap().hwnd();
        send(hwnd, WM_MOUSEMOVE, 0, lparam(15, 50));
        assert!(!IsWindowVisible(ghost_hwnd).as_bool());
        assert_eq!(
            state.crop_ghost.borrow().as_ref().unwrap().hwnd(),
            ghost_hwnd
        );
        send(hwnd, WM_MOUSEMOVE, 0, lparam(-57, 50));
        assert!(IsWindowVisible(ghost_hwnd).as_bool());
        let dpi = GetDpiForWindow(hwnd).max(96);
        let gap = ((12 * dpi as i32) + 48) / 96;
        assert_eq!(window_rect(preview_hwnd).left - initial.right, gap);
        assert_eq!(win_size(preview_hwnd).0, 260);

        send(hwnd, WM_LBUTTONUP, 0, lparam(-57, 50));
        assert!(state.crop_ghost.borrow().is_none() && state.crop_preview.borrow().is_none());
        assert!(state.crop_job.borrow().is_none());
        let dibs_live = |s: &State| {
            let d = s.crop_dibs.borrow();
            (!d.0.dc.is_invalid(), !d.1.dc.is_invalid())
        };
        assert_eq!(dibs_live(state), (true, true));
        pump_jobs(hwnd, state);

        let expanded = window_rect(hwnd);
        assert_eq!(expanded.left, initial.left - 60);
        assert_eq!(expanded.right, initial.right);
        assert_eq!(layer_sz(state), (260, 100));

        // Switching out of crop mode releases cached DIBs; Undo restores exact 200x100 pin rect
        context_menu::execute(hwnd, state, 0x42).unwrap();
        assert_eq!(dibs_live(state), (false, false));
        assert!(pin_settings_history::step(hwnd, state, false).unwrap());
        super::super::crop_window::sync(hwnd, state).unwrap();
        assert_eq!(window_rect(hwnd), initial);
    }
}

#[test]
fn rotate90_cw_command_swaps_200x100_pin_around_center_and_undoes_cleanly() {
    unsafe {
        let doc = make_pin(400, 260, 200, 100);
        let (hwnd, state) = (doc.window.0, &doc.state);
        let before = window_rect(hwnd);
        assert_eq!(
            (pin_settings::ROTATE_CCW, pin_settings::ROTATE_CW),
            (112, 113)
        );

        context_menu::execute(hwnd, state, rotate_input::CW).unwrap();
        pump_jobs(hwnd, state);

        let after = window_rect(hwnd);
        assert_eq!(win_size(hwnd), (100, 200));
        assert!(((after.left + after.right) / 2 - (before.left + before.right) / 2).abs() <= 1);
        assert!(((after.top + after.bottom) / 2 - (before.top + before.bottom) / 2).abs() <= 1);

        context_menu::execute(hwnd, state, context_menu::UNDO).unwrap();
        assert_eq!(window_rect(hwnd), before);
        assert_eq!(layer_sz(state), (200, 100));
    }
}

#[test]
fn visible_crop_reframe_and_rotate_never_expose_stale_unmasked_geometry() {
    use std::cell::Cell;
    use windows::Win32::Graphics::Gdi::{
        CreateRectRgn, DeleteObject, GetRgnBox, GetWindowRgn, NULLREGION, RGN_ERROR,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

    type ProbeState = (Cell<bool>, Cell<u32>);
    unsafe extern "system" fn probe(
        h: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        _: usize,
        data: usize,
    ) -> LRESULT {
        if msg == WM_WINDOWPOSCHANGED && lp.0 != 0 {
            let pos = &*(lp.0 as *const WINDOWPOS);
            if !pos.flags.contains(SWP_NOSIZE) && pos.cx > 0 && pos.cy > 0 {
                let (stale, count) = &*(data as *const ProbeState);
                count.set(count.get() + 1);
                let st = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const State);
                let rgn = CreateRectRgn(0, 0, 0, 0);
                let kind = GetWindowRgn(h, rgn);
                let mut rbox = RECT::default();
                let _ = GetRgnBox(rgn, &mut rbox);
                let _ = DeleteObject(rgn.into());
                let masked = kind != RGN_ERROR && (kind == NULLREGION || rbox.right <= rbox.left);
                let factor = GetDpiForWindow(h).max(1) as f32 / 96.0;
                let ready = st.canvas.borrow().client_size.is_some_and(|sz| {
                    (sz.x * factor - pos.cx as f32).abs() < 1.0
                        && (sz.y * factor - pos.cy as f32).abs() < 1.0
                });
                if !masked && !ready {
                    stale.set(true);
                }
            }
        }
        DefSubclassProc(h, msg, wp, lp)
    }

    unsafe {
        let doc = make_pin(360, 220, 160, 100);
        let (hwnd, state) = (doc.window.0, &doc.state);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        send(hwnd, WM_PAINT, 0, LPARAM(0));
        let tracked: ProbeState = (Cell::new(false), Cell::new(0));
        assert!(SetWindowSubclass(hwnd, Some(probe), 991, &tracked as *const _ as usize).as_bool());
        command(hwnd, state, START);
        for x in [40, -30] {
            send(hwnd, WM_LBUTTONDOWN, 0, lparam(0, 50));
            send(hwnd, WM_MOUSEMOVE, 0, lparam(x, 50));
            send(hwnd, WM_LBUTTONUP, 0, lparam(x, 50));
        }
        context_menu::execute(hwnd, state, rotate_input::CW).unwrap();
        let _ = RemoveWindowSubclass(hwnd, Some(probe), 991);
        assert!(!tracked.0.get() && tracked.1.get() >= 3);
    }
}
