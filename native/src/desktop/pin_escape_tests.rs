//! Real host-message regressions on an isolated desktop; no input injection or substitution for ordinary-foreground manual testing.
use super::*;
use crate::desktop::{Apartment, Window};
use crate::editor::Tool;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

#[path = "animated_pin_window_tests.rs"]
mod animated_pin_window_tests;

thread_local! {
    static MOVE_ENTRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static EXIT_ON_MOVE_COPY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MOVE_COPY_WHILE_MOVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
unsafe extern "system" fn observed_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_ENTERSIZEMOVE {
        MOVE_ENTRIES.set(MOVE_ENTRIES.get() + 1);
    }
    if msg == WM_MOVING && EXIT_ON_MOVE_COPY.get() && !MOVE_COPY_WHILE_MOVING.get() {
        let mut keys = [0u8; 256];
        keys[VK_CONTROL.0 as usize] = 0x80;
        SetKeyboardState(&keys).unwrap();
    }
    let result = crate::desktop::procedure::window_proc(hwnd, msg, wp, lp);
    if msg == crate::desktop::clipboard_input::MOVE_COPY && EXIT_ON_MOVE_COPY.get() {
        let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State);
        MOVE_COPY_WHILE_MOVING
            .set(super::animation::moving(state) && state.copy_job.borrow().is_some());
        crate::desktop::copy_job::cancel(state);
        SetKeyboardState(&[0u8; 256]).unwrap();
    }
    result
}

struct Keys([u8; 256]);
impl Keys {
    unsafe fn held(held: &[VIRTUAL_KEY]) -> Self {
        let mut original = [0; 256];
        GetKeyboardState(&mut original).unwrap();
        let mut keys = [0; 256];
        for key in held {
            keys[key.0 as usize] = 0x80;
        }
        SetKeyboardState(&keys).unwrap();
        Self(original)
    }
}
impl Drop for Keys {
    fn drop(&mut self) {
        unsafe { SetKeyboardState(&self.0).unwrap() };
    }
}
struct Fixture {
    panel: Window,
    owner: Window,
    state: Box<State>,
    class: HSTRING,
    instance: HINSTANCE,
}
impl Fixture {
    unsafe fn new(pinned: bool) -> Self {
        let image = crate::image_decode::Image {
            width: 4,
            height: 4,
            pixels: [10, 20, 30, 255].repeat(16).into(),
        };
        Self::with_state(State::new(Some(image), pinned).unwrap())
    }

    unsafe fn with_state(state: State) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
        let class = HSTRING::from(format!(
            "Otter.Native.PinEscape.{}",
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        assert_ne!(
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: PCWSTR(class.as_ptr()),
                lpfnWndProc: Some(observed_proc),
                ..Default::default()
            }),
            0
        );
        let state = Box::new(state);
        let owner = Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class.as_ptr()),
                w!("pin escape fixture"),
                WS_POPUP,
                0,
                0,
                320,
                240,
                None,
                None,
                Some(instance),
                Some((&*state as *const State).cast()),
            )
            .unwrap(),
        );
        let panel = crate::desktop::tool_panel::create(owner.0, &state, false).unwrap();
        Self {
            panel,
            owner,
            state,
            class,
            instance,
        }
    }
    unsafe fn escape(&self, repeat: bool) {
        SendMessageW(
            self.owner.0,
            WM_KEYDOWN,
            Some(WPARAM(VK_ESCAPE.0 as usize)),
            Some(LPARAM(if repeat { 1 << 30 } else { 0 })),
        );
    }
    unsafe fn alive(&self) -> bool {
        self.state.lifetime.owns(self.owner.0) && IsWindow(Some(self.owner.0)).as_bool()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            if self.alive() {
                DestroyWindow(self.owner.0).unwrap();
            }
            self.panel.0 = HWND::default();
            self.owner.0 = HWND::default();
            UnregisterClassW(PCWSTR(self.class.as_ptr()), Some(self.instance)).unwrap();
        }
    }
}

#[test]
fn idle_pinned_escape_closes_only_its_host_and_owned_panel() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        for key in [VK_ESCAPE, VK_DELETE] {
            let selected = Fixture::new(true);
            let other = Fixture::new(true);
            assert_eq!(
                SendMessageW(selected.owner.0, WM_NCHITTEST, None, None).0,
                HTCAPTION as isize
            );
            let wp = Some(WPARAM(key.0 as usize));
            SendMessageW(selected.owner.0, WM_KEYDOWN, wp, Some(LPARAM(1 << 30)));
            assert!(selected.alive(), "repeat {:?}", key);
            SendMessageW(selected.owner.0, WM_KEYDOWN, wp, None);
            assert!(!selected.alive(), "idle key {:?}", key);
            assert!(!IsWindow(Some(selected.panel.0)).as_bool());
            assert!(!selected.state.exit_requested.get());
            assert!(other.alive());
        }
    }
}

#[test]
fn drawing_escape_cancels_then_a_fresh_idle_escape_closes_without_switching_tool() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        let fixture = Fixture::new(true);
        SendMessageW(fixture.owner.0, WM_KEYDOWN, Some(WPARAM(0x42)), None);
        assert_eq!(fixture.state.canvas.borrow().tool, Tool::Brush);
        let mut client = RECT::default();
        GetClientRect(fixture.owner.0, &mut client).unwrap();
        // Pinned content is centered with preserved aspect ratio; the client's top-left corner may be padding rather than a valid drawing position.
        let center = LPARAM((client.right / 2) as isize | ((client.bottom / 2) as isize) << 16);
        SendMessageW(fixture.owner.0, WM_LBUTTONDOWN, None, Some(center));
        assert!(fixture.state.canvas.borrow().editor.draft().is_some());
        fixture.escape(false);
        assert!(fixture.alive());
        assert!(fixture.state.canvas.borrow().editor.draft().is_none());
        assert_eq!(fixture.state.canvas.borrow().tool, Tool::Brush);
        fixture.escape(true);
        assert!(
            fixture.alive(),
            "repeat after cancellation must not close the pin"
        );
        fixture.escape(false);
        assert!(!fixture.alive());
    }
}

#[test]
fn visible_editing_toolbar_and_idle_annotation_selection_do_not_block_pin_deletion() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        for tool in [Tool::Select, Tool::Brush, Tool::Line] {
            let f = Fixture::new(true);
            crate::desktop::tool_panel::prepare(f.panel.0, &f.state).unwrap();
            let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
            f.state.canvas.borrow_mut().select_tool(tool);
            if tool == Tool::Select {
                f.state.canvas.borrow_mut().selected = Some((0, 0));
            }
            f.escape(false);
            assert!(!f.alive());
            assert!(!IsWindow(Some(f.panel.0)).as_bool());
            assert!(!f.state.exit_requested.get());
        }
    }
}

#[test]
fn pan_gesture_cancels_before_a_fresh_escape_can_close() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        let fixture = Fixture::new(true);
        SendMessageW(
            fixture.owner.0,
            WM_LBUTTONDOWN,
            None,
            Some(LPARAM(1 | (1 << 16))),
        );
        assert!(fixture.state.canvas.borrow().drag.is_some());
        fixture.escape(false);
        assert!(fixture.alive());
        assert!(fixture.state.canvas.borrow().drag.is_none());
        fixture.escape(true);
        assert!(fixture.alive());
        fixture.escape(false);
        assert!(!fixture.alive());
    }
}

#[test]
fn modifiers_modal_capture_and_group_lock_do_not_delete_the_pin() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        let fixture = Fixture::new(true);
        for key in [VK_CONTROL, VK_SHIFT, VK_MENU] {
            let _modifier = Keys::held(&[key]);
            fixture.escape(false);
            assert!(fixture.alive());
        }
        for flag in [
            &*fixture.state.file_dialog,
            &*fixture.state.capture_active,
            &fixture.state.group_locked,
            &fixture.state.group_hidden,
        ] {
            flag.set(true);
            fixture.escape(false);
            assert!(fixture.alive());
            flag.set(false);
        }
        let modal = std::rc::Rc::new(std::cell::Cell::new(true));
        fixture.state.modals.register(&modal);
        fixture.escape(false);
        assert!(fixture.alive());
        modal.set(false);
        fixture.escape(false);
        assert!(!fixture.alive());
    }
}

#[test]
fn unpinned_workspace_escape_does_not_close_the_window() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        let fixture = Fixture::new(false);
        fixture.escape(false);
        assert!(fixture.alive());
    }
}

unsafe fn move_escape(fixture: &Fixture, repeat: bool) -> MSG {
    PostMessageW(
        Some(fixture.owner.0),
        WM_KEYDOWN,
        WPARAM(VK_ESCAPE.0 as usize),
        LPARAM(if repeat { 1 << 30 } else { 0 }),
    )
    .unwrap();
    let mut message = MSG::default();
    assert!(PeekMessageW(
        &mut message,
        Some(fixture.owner.0),
        WM_KEYDOWN,
        WM_KEYDOWN,
        PM_REMOVE
    )
    .as_bool());
    message
}

#[test]
fn system_move_escape_becomes_close_without_exiting_or_rolling_back_first() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        let selected = Fixture::new(true);
        let other = Fixture::new(true);
        SendMessageW(selected.owner.0, WM_ENTERSIZEMOVE, None, None);
        SetWindowPos(
            selected.owner.0,
            None,
            160,
            180,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
        let message = move_escape(&selected, false);
        assert!(
            selected.alive(),
            "hook must not destroy a window inside the system loop"
        );
        assert_eq!(
            message.message, WM_CLOSE,
            "system loop must not receive Esc and roll back"
        );
        assert_eq!(message.hwnd, selected.owner.0);
        let mut rect = RECT::default();
        GetWindowRect(selected.owner.0, &mut rect).unwrap();
        assert_eq!((rect.left, rect.top), (160, 180));
        DispatchMessageW(&message);
        assert!(!selected.alive());
        assert!(!IsWindow(Some(selected.panel.0)).as_bool());
        assert!(other.alive());
        // A retired thread filter must not contaminate the next ordinary move.
        assert_eq!(move_escape(&other, false).message, WM_KEYDOWN);
        SendMessageW(other.owner.0, WM_ENTERSIZEMOVE, None, None);
        SendMessageW(other.owner.0, WM_EXITSIZEMOVE, None, None);
        assert!(other.alive());
    }
}

#[test]
fn cancelled_system_move_releases_escape_hook_without_exit_message() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        let selected = Fixture::new(true);
        let other = Fixture::new(true);
        SendMessageW(selected.owner.0, WM_ENTERSIZEMOVE, None, None);
        assert_eq!(move_escape(&selected, false).message, WM_CLOSE);
        SendMessageW(selected.owner.0, WM_CANCELMODE, None, None);
        assert_eq!(move_escape(&other, false).message, WM_KEYDOWN);
        assert!(selected.alive());
        assert!(other.alive());
    }
}

#[test]
fn system_move_release_repeat_modifiers_and_unpinned_do_not_delete() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        for (pinned, repeat, modifier, escape) in [
            (true, false, false, false),
            (true, true, false, true),
            (true, false, true, true),
            (false, false, false, true),
        ] {
            let fixture = Fixture::new(pinned);
            let _modifier = Keys::held(if modifier { &[VK_CONTROL] } else { &[] });
            SendMessageW(fixture.owner.0, WM_ENTERSIZEMOVE, None, None);
            if escape {
                assert_eq!(move_escape(&fixture, repeat).message, WM_KEYDOWN);
            }
            SendMessageW(fixture.owner.0, WM_EXITSIZEMOVE, None, None);
            assert!(fixture.alive());
        }
    }
}

#[test]
fn actual_system_move_loop_dispatches_escape_as_close() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let _keys = Keys::held(&[]);
        let fixture = Fixture::new(true);
        let _ = ShowWindow(fixture.owner.0, SW_SHOWNOACTIVATE);
        MOVE_ENTRIES.set(0);
        PostMessageW(
            Some(fixture.owner.0),
            WM_KEYDOWN,
            WPARAM(VK_RIGHT.0 as usize),
            LPARAM(0),
        )
        .unwrap();
        PostMessageW(
            Some(fixture.owner.0),
            WM_KEYDOWN,
            WPARAM(VK_ESCAPE.0 as usize),
            LPARAM(0),
        )
        .unwrap();
        // Actually enter DefWindowProc's system move loop; enqueue only to the isolated test window without injecting desktop input.
        SendMessageW(
            fixture.owner.0,
            WM_SYSCOMMAND,
            Some(WPARAM(SC_MOVE as usize)),
            None,
        );
        assert!(
            MOVE_ENTRIES.get() > 0,
            "system move must actually enter its loop"
        );
        assert!(
            !fixture.alive(),
            "native move loop must dispatch close instead of cancelling position"
        );
    }
}

#[test]
fn actual_system_move_loop_dispatches_ctrl_c_copy_without_aborting_or_closing() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        struct ResetExitFlag;
        impl Drop for ResetExitFlag {
            fn drop(&mut self) {
                EXIT_ON_MOVE_COPY.set(false);
            }
        }
        EXIT_ON_MOVE_COPY.set(true);
        let _reset = ResetExitFlag;
        for pinned in [true, false] {
            let _keys = Keys::held(&[]);
            let fixture = Fixture::new(pinned);
            let _ = ShowWindow(fixture.owner.0, SW_SHOWNOACTIVATE);
            MOVE_ENTRIES.set(0);
            MOVE_COPY_WHILE_MOVING.set(false);
            PostMessageW(
                Some(fixture.owner.0),
                WM_KEYDOWN,
                WPARAM(VK_RIGHT.0 as usize),
                LPARAM(0),
            )
            .unwrap();
            PostMessageW(Some(fixture.owner.0), WM_KEYDOWN, WPARAM(0x43), LPARAM(0)).unwrap();
            PostMessageW(
                Some(fixture.owner.0),
                WM_KEYDOWN,
                WPARAM(VK_RETURN.0 as usize),
                LPARAM(0),
            )
            .unwrap();
            SendMessageW(
                fixture.owner.0,
                WM_SYSCOMMAND,
                Some(WPARAM(SC_MOVE as usize)),
                None,
            );
            assert!(MOVE_ENTRIES.get() > 0, "pinned={pinned}");
            assert!(
                MOVE_COPY_WHILE_MOVING.get(),
                "Ctrl+C must start copy while system move remains active: pinned={pinned}"
            );
            assert!(fixture.alive(), "pinned={pinned}");
            assert!(
                fixture.state.copy_job.borrow().is_some(),
                "Ctrl+C during modal system move must start copy: pinned={pinned}"
            );
            crate::desktop::copy_job::cancel(&fixture.state);
        }
    }
}

#[test]
fn canvas_drag_ctrl_c_retires_non_redaction_gesture_but_never_leaks_redaction_draft() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let center = crate::viewport::Point { x: 160.0, y: 120.0 };
        let brush = Fixture::new(true);
        crate::desktop::pin_window::fit(brush.owner.0, &brush.state);
        brush.state.canvas.borrow_mut().select_tool(Tool::Brush);
        assert!(brush.state.canvas.borrow_mut().pointer_down(center));
        assert_ne!(GetCapture(), brush.owner.0);
        assert!(brush.state.canvas.borrow().editor.draft().is_some());
        {
            let _ctrl = Keys::held(&[VK_CONTROL]);
            SendMessageW(
                brush.owner.0,
                WM_KEYDOWN,
                Some(WPARAM(0x43)),
                Some(LPARAM(0)),
            );
        }
        assert!(brush.state.canvas.borrow().editor.draft().is_none());
        assert!(
            brush.state.copy_job.borrow().is_some(),
            "non-redaction drag without capture must still cancel and copy"
        );
        crate::desktop::copy_job::cancel(&brush.state);

        let mosaic = Fixture::new(true);
        crate::desktop::pin_window::fit(mosaic.owner.0, &mosaic.state);
        mosaic.state.canvas.borrow_mut().select_tool(Tool::Mosaic);
        assert!(mosaic.state.canvas.borrow_mut().pointer_down(center));
        assert!(mosaic.state.canvas.borrow().editor.draft().is_some());
        {
            let _ctrl = Keys::held(&[VK_CONTROL]);
            SendMessageW(
                mosaic.owner.0,
                WM_KEYDOWN,
                Some(WPARAM(0x43)),
                Some(LPARAM(0)),
            );
        }
        assert!(
            mosaic.state.canvas.borrow().editor.draft().is_some(),
            "active redaction draft must not be discarded to publish unredacted pixels"
        );
        assert!(mosaic.state.copy_job.borrow().is_none());
    }
}
