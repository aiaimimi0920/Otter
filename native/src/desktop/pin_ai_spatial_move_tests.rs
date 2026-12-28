//! Observe the committed host frame before its normal follow handler can repair a late popup.
use super::{rect, solid_image, AiTarget, AiTask, PresetFlow, TaskStatus, Zeroizing};
use crate::{
    desktop::{
        application::chrome, document_window::DocumentWindow, pin_ai_spatial, pin_border_style,
        pin_window, tool_panel, workspace_window_fixture, Apartment, State,
    },
    pin_geometry::PinRect,
};
use std::cell::RefCell;
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{GetFocus, GetKeyboardState, SetKeyboardState, VK_CONTROL},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

unsafe fn bounds(hwnd: HWND) -> RECT {
    let mut rc = RECT::default();
    GetWindowRect(hwnd, &mut rc).unwrap();
    rc
}

unsafe fn fixture() -> DocumentWindow {
    let doc = DocumentWindow::create_at(
        workspace_window_fixture::register(),
        State::new(Some(solid_image(320, 180, [10, 30, 60, 255])), true).unwrap(),
        PinRect {
            x: 100,
            y: 120,
            width: 320,
            height: 180,
        },
    )
    .unwrap();
    doc.show_content(SW_SHOWNORMAL);
    pin_ai_spatial::toggle_panel(doc.window.0, &doc.state).unwrap();
    assert!(!IsWindowVisible(doc.panel.0).as_bool());
    doc
}

unsafe fn ctrl_e(host: HWND) {
    let mut old = [0; 256];
    GetKeyboardState(&mut old).unwrap();
    let mut keys = [0; 256];
    keys[VK_CONTROL.0 as usize] = 0x80;
    SetKeyboardState(&keys).unwrap();
    SendMessageW(host, WM_KEYDOWN, Some(WPARAM(0x45)), None);
    SetKeyboardState(&old).unwrap();
}

unsafe fn move_to(host: HWND, x: i32, y: i32) {
    SetWindowPos(
        host,
        None,
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    )
    .unwrap();
}

#[derive(Debug)]
struct Frame {
    host: RECT,
    ai: RECT,
    ctrl: Option<RECT>,
}
thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}
unsafe extern "system" fn observe(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGED {
        let read = |h: HWND| {
            let mut rc = RECT::default();
            (IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut rc).is_ok()).then_some(rc)
        };
        if let Some(host) = read(hwnd) {
            let frame = Frame {
                host,
                ai: read(HWND(data as *mut _)).unwrap_or_default(),
                ctrl: read(HWND(id as *mut _)),
            };
            FRAMES.with_borrow_mut(|frames| frames.push(frame));
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn drag(ctrl_visible: bool) {
    let _apt = Apartment::new().unwrap();
    let doc = fixture();
    let host = doc.window.0;
    let ctrl = doc.panel.0;
    let ai = doc
        .state
        .pin_ai_spatial
        .borrow()
        .panel
        .as_ref()
        .unwrap()
        .hwnd();
    if ctrl_visible {
        ctrl_e(host);
    }
    assert_eq!(IsWindowVisible(ctrl).as_bool(), ctrl_visible);
    let dpi = GetDpiForWindow(host).max(96);
    let px = |v: i32| (v * dpi as i32 + 48) / 96;
    let work = tool_panel::position::work_area(&bounds(host)).unwrap();
    let expected = |target| {
        let outer = pin_border_style::outer_rect(host, &doc.state, target, dpi);
        let x = outer.left - px(12);
        rect(x, outer.bottom, x + px(152), outer.bottom + px(38))
    };
    SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
    assert!(pin_window::preview::active(&doc.state));
    // Only opaque HWND values cross the subclass boundary; no stack pointer can escape on unwind.
    SetWindowSubclass(host, Some(observe), ctrl.0 as usize, ai.0 as usize)
        .ok()
        .unwrap();
    for step in 0..24 {
        let x = work.left + px(32) + step * 2;
        let y = work.top + px(110) + step;
        let target = rect(x, y, x + 320, y + 180);
        let want = expected(target);
        FRAMES.with_borrow_mut(Vec::clear);
        move_to(host, x, y);
        FRAMES.with_borrow(|frames| {
            assert!(
                frames.iter().any(|f| f.host == target),
                "step {step}: {frames:?}"
            );
            for f in frames.iter().filter(|f| f.host == target) {
                assert_eq!(f.ai, want, "step {step}: {f:?}");
                assert_eq!(f.ctrl.is_some(), ctrl_visible);
                if let Some(bar) = f.ctrl {
                    let outer = pin_border_style::outer_rect(host, &doc.state, target, dpi);
                    assert_eq!(bar.left, f.ai.left);
                    assert_eq!(bar.bottom, outer.top);
                    assert_eq!(bar.bottom - bar.top, px(38));
                }
            }
        });
        assert_eq!(bounds(ai), want);
    }
    RemoveWindowSubclass(host, Some(observe), ctrl.0 as usize)
        .ok()
        .unwrap();
    SendMessageW(host, WM_EXITSIZEMOVE, None, None);
    assert!(!pin_window::preview::active(&doc.state));
    move_to(host, work.left + px(100), work.top + px(120));
    assert_eq!(bounds(ai), expected(bounds(host)));
    chrome::hide_pin(host, &doc.state).unwrap();
    for window in [host, ctrl, ai] {
        assert!(
            !IsWindowVisible(window).as_bool(),
            "still visible: {window:?}"
        );
    }
}

#[test]
fn alt_e_alone_commits_every_drag_frame_then_follows_normal_moves_and_hide() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe { drag(false) });
}

#[test]
fn alt_e_and_ctrl_e_commit_the_same_frame_flush_on_opposite_edges() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe { drag(true) });
}

#[test]
fn stationary_ctrl_e_toggle_reflows_ai_and_drag_uses_the_next_stack() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let doc = fixture();
        let host = doc.window.0;
        let ai = doc
            .state
            .pin_ai_spatial
            .borrow()
            .panel
            .as_ref()
            .unwrap()
            .hwnd();
        let work = tool_panel::position::work_area(&bounds(host)).unwrap();
        move_to(host, work.left + 80, work.top);
        let pin = bounds(host);
        assert_eq!(bounds(ai).top, pin.bottom);
        ctrl_e(host);
        assert!(IsWindowVisible(doc.panel.0).as_bool());
        assert_eq!(bounds(doc.panel.0).top, pin.bottom);
        assert_eq!(bounds(ai).top, bounds(doc.panel.0).bottom);
        let next = rect(pin.left + 5, pin.top + 3, pin.right + 5, pin.bottom + 3);
        let batch = tool_panel::moving_positions(host, &doc.state, next).unwrap();
        assert_eq!(batch[0].0, doc.panel.0);
        assert_eq!(
            batch.iter().find(|(h, _)| *h == ai).unwrap().1.top,
            batch[0].1.bottom
        );
        ctrl_e(host);
        assert!(!IsWindowVisible(doc.panel.0).as_bool());
        assert_eq!(bounds(host), pin);
        assert_eq!(bounds(ai).top, pin.bottom);
    });
}

#[test]
fn moving_an_inline_draft_preserves_focus_font_and_cached_region() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = Apartment::new().unwrap();
        let doc = fixture();
        let host = doc.window.0;
        let panel = {
            let mut s = doc.state.pin_ai_spatial.borrow_mut();
            s.tasks.push(AiTask {
                id: 1,
                target: AiTarget::WholePin,
                prompt: Zeroizing::new(String::new()),
                preset: PresetFlow::None,
                references: vec![],
                status: TaskStatus::Editing,
            });
            s.editing_task_id = Some(1);
            s.panel.clone().unwrap()
        };
        panel
            .sync_and_place(host, &doc.state, true, Some("草稿"))
            .unwrap();
        let ai = panel.hwnd();
        let edit = FindWindowExW(Some(ai), None, w!("EDIT"), None).unwrap();
        let font = || SendMessageW(edit, WM_GETFONT, None, None);
        let first = font();
        assert_ne!(first.0, 0);
        assert_eq!(GetFocus(), edit);
        let rc = bounds(ai);
        {
            use neuro_mini_ui::theme::{Graphite, Preference};
            for (mode, theme) in [
                (Preference::Light, Graphite::Light),
                (Preference::Dark, Graphite::Dark),
            ] {
                crate::desktop::strip_theme::publish(mode);
                let dc = GetDC(Some(edit));
                SendMessageW(
                    ai,
                    WM_CTLCOLOREDIT,
                    Some(WPARAM(dc.0 as usize)),
                    Some(LPARAM(edit.0 as isize)),
                );
                let colors = (GetTextColor(dc), GetBkColor(dc));
                ReleaseDC(Some(edit), dc);
                let c = theme.colors();
                let rgb = crate::desktop::pin_layer_tree_paint::gdi_rgb;
                assert_eq!(colors, (rgb(c.text), rgb(c.field)));
                assert_eq!(GetFocus(), edit);
                assert_eq!(panel.read_inline_text(), "草稿");
                assert_eq!(bounds(ai), rc);
            }
        }
        let radius = (9 * GetDpiForWindow(host).max(96) as i32 + 48) / 96;
        let shape = CreateRoundRectRgn(
            0,
            0,
            rc.right - rc.left + 1,
            rc.bottom - rc.top + 1,
            2 * radius,
            2 * radius,
        );
        let actual = CreateRectRgn(0, 0, 0, 0);
        let matches = GetWindowRgn(ai, actual).0 != 0 && EqualRgn(actual, shape).as_bool();
        let _ = DeleteObject(actual.into());
        let _ = DeleteObject(shape.into());
        assert!(matches);
        // A distinct test region makes even a redundant same-shape SetWindowRgn observable.
        let marker = CreateRectRgn(1, 1, 90, 35);
        assert_ne!(SetWindowRgn(ai, Some(marker), false), 0);
        panel.sync_and_place(host, &doc.state, false, None).unwrap();
        move_to(host, 155, 190);
        let mut region = RECT::default();
        GetWindowRgnBox(ai, &mut region);
        assert_eq!(region, rect(1, 1, 90, 35));
        assert_eq!(panel.read_inline_text(), "草稿");
        assert_eq!(GetFocus(), edit);
        assert_eq!(font(), first);
        assert_eq!(bounds(ai).top, bounds(host).bottom);
    });
}
