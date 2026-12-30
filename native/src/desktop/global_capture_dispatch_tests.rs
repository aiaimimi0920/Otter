//! Real admission/command dispatch on hidden HWNDs; inject only final selection callbacks, without desktop reads/system hotkey registration.
use super::*;
use crate::ui_text::{self, DisplayLanguage};
use std::{cell::Cell, rc::Rc};
struct LanguageReset(DisplayLanguage);
impl Drop for LanguageReset {
    fn drop(&mut self) {
        ui_text::set_language(self.0);
    }
}

unsafe fn window() -> crate::desktop::Window {
    crate::desktop::Window(
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("hotkey fixture"),
            WS_POPUP,
            -32000,
            -32000,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap(),
    )
}
unsafe fn trigger(hwnd: HWND, state: &State, start: impl FnOnce(usize)) {
    dispatch_with(
        hwnd,
        state,
        WM_HOTKEY,
        WPARAM(LIVE_ID as usize),
        LPARAM(((LIVE_KEY << 16) | MOD_CONTROL.0) as isize),
        start,
    );
}
#[test]
fn tutorial_hotkey_dispatches_without_a_primary_binding_but_not_when_suppressed_or_stale() {
    use crate::desktop::{capture_input::TUTORIAL, shortcut_registry};
    unsafe {
        let window = window();
        let state = State::new(None, false).unwrap();
        let mut slots = [None; crate::shortcut_policy::GLOBAL.len()];
        let chord = crate::shortcut_policy::Chord {
            key: b'9',
            modifiers: crate::shortcut_policy::CTRL,
        };
        assert_eq!(crate::shortcut_policy::GLOBAL[14].0, "capture.tutorial");
        slots[14] = Some((998, chord));
        shortcut_registry::fixture_attached(&state, slots);
        assert!(!state.global_capture.get());
        let trigger = || {
            let mut fired = None;
            dispatch_with(
                window.0,
                &state,
                WM_HOTKEY,
                WPARAM(998),
                LPARAM(((u32::from(chord.key) << 16) | MOD_CONTROL.0) as isize),
                |command| fired = Some(command),
            );
            fired
        };
        assert_eq!(trigger(), Some(TUTORIAL));
        state.shortcut_host.suppressed.set(true);
        assert_eq!(trigger(), None);
        state.shortcut_host.suppressed.set(false);
        state.capture_active.set(true);
        assert_eq!(trigger(), None);
        state.capture_active.set(false);
        shortcut_registry::close(window.0, &state);
        assert_eq!(trigger(), None);
    }
}
#[test]
fn live_hotkey_dispatches_live_only_and_pending_request_prevents_a_second_selection() {
    unsafe {
        let window = window();
        let state = State::new(None, false).unwrap();
        update(&state, true, |_, _| Ok(())).unwrap();
        let stamp = state.canvas.borrow().editor.document_stamp();
        let mut count = 0;
        for _ in 0..3 {
            trigger(window.0, &state, |command| {
                assert_eq!(command, crate::desktop::capture_input::live::COMMAND);
                count += 1;
                *state.live_request.borrow_mut() =
                    Some(crate::desktop::capture_input::live::Request::Region(RECT {
                        left: -100,
                        top: 10,
                        right: -50,
                        bottom: 60,
                    }));
            });
        }
        assert_eq!(count, 1);
        assert!(stamp.matches(&state.canvas.borrow().editor));
        assert!(state.new_pin.borrow().is_none());
        assert!(!state.capture_active.get() && !state.file_dialog.get());
        state.live_request.borrow_mut().take(); // After cancellation/settlement, the next keystroke may select again.
        trigger(window.0, &state, |command| {
            assert_eq!(command, crate::desktop::capture_input::live::COMMAND);
            count += 1;
        });
        assert_eq!(count, 2);
        update(&state, false, |_, _| Ok(())).unwrap();
    }
}
#[test]
fn live_selection_rejects_missing_registration_modal_disabled_closed_and_borrowed_state() {
    unsafe {
        let window = window();
        let state = State::new(None, false).unwrap();
        update(&state, true, |_, _| Ok(())).unwrap();
        for flag in [&state.capture_active, &state.file_dialog] {
            flag.set(true);
            trigger(window.0, &state, |_| panic!("busy selection"));
            flag.set(false);
        }
        for flag in [&state.global_capture, &state.global_live_capture] {
            flag.set(false);
            trigger(window.0, &state, |_| panic!("unregistered selection"));
            flag.set(true);
        }
        let other = Rc::new(Cell::new(true));
        state.modals.register(&other);
        trigger(window.0, &state, |_| panic!("another document owns modal"));
        other.set(false);
        let _ = EnableWindow(window.0, false);
        trigger(window.0, &state, |_| panic!("disabled owner"));
        let _ = EnableWindow(window.0, true);
        {
            let _canvas = state.canvas.borrow_mut();
            trigger(window.0, &state, |_| panic!("borrowed canvas"));
        }
        {
            let _pending = state.live_request.borrow_mut();
            trigger(window.0, &state, |_| panic!("borrowed request"));
        }
        DestroyWindow(window.0).unwrap();
        trigger(window.0, &state, |_| panic!("closed owner"));
        update(&state, false, |_, _| Ok(())).unwrap();
    }
}
#[test]
fn popup_menu_scope_admits_capture_hotkey_without_host_restore_while_real_modal_still_blocks() {
    unsafe {
        let window = window();
        let state = State::new(None, false).unwrap();
        state.modals.register(&state.file_dialog);
        update(&state, true, |_, _| Ok(())).unwrap();
        let mut fired = Vec::new();
        {
            let _dialog = crate::desktop::file_dialog::Guard::begin(&state.file_dialog).unwrap();
            assert!(state.modals.blocked());
            assert!(!state.modals.has_active_popup());
            dispatch_with(
                window.0,
                &state,
                WM_HOTKEY,
                WPARAM(ID as usize),
                LPARAM(((KEY << 16) | MOD_CONTROL.0) as isize),
                |_| panic!("real modal must still block capture hotkey"),
            );
            let _popup = state.modals.enter_popup(&state.file_dialog);
            assert!(state.modals.blocked());
            assert!(state.modals.has_active_popup());
            dispatch_with(
                window.0,
                &state,
                WM_HOTKEY,
                WPARAM(ID as usize),
                LPARAM(((KEY << 16) | MOD_CONTROL.0) as isize),
                |cmd| fired.push(cmd),
            );
        }
        assert_eq!(fired, [crate::desktop::capture_input::DEFAULT]);
        assert!(!state.file_dialog.get());
        {
            use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
            let export = crate::desktop::Window(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("export"),
                    WS_POPUP,
                    -32000,
                    -32000,
                    1,
                    1,
                    Some(window.0),
                    None,
                    None,
                    None,
                )
                .unwrap(),
            );
            let _ = ShowWindow(export.0, SW_SHOWNOACTIVATE);
            let scope = state.modals.enter_export(export.0);
            let capture = || {
                let mut received = None;
                dispatch_with(
                    window.0,
                    &state,
                    WM_HOTKEY,
                    WPARAM(ID as usize),
                    LPARAM(((KEY << 16) | MOD_CONTROL.0) as isize),
                    |cmd| received = Some(cmd),
                );
                assert!(!state.modals.has_active_popup());
                received
            };
            assert_eq!(capture(), Some(crate::desktop::capture_input::DEFAULT));
            trigger(window.0, &state, |_| panic!("live capture during export"));
            let file = crate::desktop::file_dialog::Guard::begin(&state.file_dialog).unwrap();
            assert_eq!(capture(), None);
            drop(file);
            let nested = crate::desktop::file_dialog::Guard::begin(&state.capture_active).unwrap();
            assert_eq!(capture(), None);
            drop(nested);
            let _ = EnableWindow(export.0, false);
            assert_eq!(capture(), None);
            drop(scope);
            assert!(!state.capture_active.get());
            assert!(!state.modals.export_open());
            assert!(!state.modals.blocked());
        }
        update(&state, false, |_, _| Ok(())).unwrap();
    }
}
#[test]
fn menu_reports_each_independent_secondary_degradation_on_every_document() {
    let _language = LanguageReset(ui_text::current_language());
    let owner = State::new(None, false).unwrap();
    let mut other = State::new(None, false).unwrap();
    other.hotkey_enabled = owner.hotkey_enabled.clone();
    other.live_hotkey_enabled = owner.live_hotkey_enabled.clone();
    other.long_hotkey_enabled = owner.long_hotkey_enabled.clone();
    other.shortcut_display = owner.shortcut_display.clone();
    // update() simulates the original three registrations. Supply the fourth
    // from the shared registry snapshot, just as a production window does.
    for state in [&owner, &other] {
        let mut policy = state.shortcut_policy.borrow_mut();
        for action in ["pin.restore-input", "group.switch-next"] {
            policy.bindings.push(crate::shortcut_policy::Binding {
                action: action.into(),
                chord: None,
            });
        }
    }
    for (language, normal, prefix, suffix) in [
        (
            DisplayLanguage::English,
            "Global capture / Live / scrolling capture",
            "Global capture (",
            " unavailable)",
        ),
        (
            DisplayLanguage::SimplifiedChinese,
            "全局截图 / Live / 长截图录制",
            "全局截图快捷键（",
            " 不可用）",
        ),
    ] {
        ui_text::set_language(language);
        let keys = "Ctrl+1 / Ctrl+2 / Ctrl+3 / Ctrl+Shift+1";
        let normal = format!("{normal}\t{keys}");
        for (mask, missing) in [
            None,
            Some("Ctrl+2"),
            Some("Ctrl+3"),
            Some("Ctrl+2 / Ctrl+3"),
            Some("Ctrl+Shift+1"),
            Some("Ctrl+2 / Ctrl+Shift+1"),
            Some("Ctrl+3 / Ctrl+Shift+1"),
            Some("Ctrl+2 / Ctrl+3 / Ctrl+Shift+1"),
        ]
        .into_iter()
        .enumerate()
        {
            update(&owner, true, |key, _| {
                if (key == Key::Live && mask & 1 != 0) || (key == Key::Long && mask & 2 != 0) {
                    Err(windows::core::Error::new(E_FAIL, "occupied"))
                } else {
                    Ok(())
                }
            })
            .unwrap();
            let mut slots = [false; crate::shortcut_policy::GLOBAL.len()];
            slots[0] = owner.global_capture.get();
            slots[1] = owner.live_hotkey_enabled.get();
            slots[2] = owner.long_hotkey_enabled.get();
            slots[10] = mask & 4 == 0;
            owner.shortcut_display.set(Some((false, slots)));
            // Check the exact Win32 label, including the accelerator column.
            let expected = missing.map_or_else(
                || normal.clone(),
                |shortcuts| format!("{prefix}{shortcuts}{suffix}\t{keys}"),
            );
            assert_eq!(label(&owner), expected, "{language:?}, mask {mask}");
            assert_eq!(label(&other), expected, "{language:?}, mask {mask}");
            update(&other, false, |_, _| panic!("non-owner release")).unwrap();
            assert_eq!(label(&owner), expected);
            assert_eq!(label(&other), expected);
            update(&owner, false, |_, _| Ok(())).unwrap();
            assert_eq!(label(&owner), normal);
            assert_eq!(label(&other), normal);
        }
    }
}

#[test]
fn capture_instant_hotkeys_do_not_restore_a_hidden_host_or_require_ctrl_one() {
    use crate::desktop::{capture_input::instant, shortcut_registry};
    unsafe {
        let owner = window();
        let state = State::new(None, false).unwrap();
        for (slot, key, command) in [
            (15, 0x2c, instant::SCREEN),
            (16, 0x7c, instant::WINDOW),
            (17, 0x87, instant::LAST),
        ] {
            let mut slots = [None; crate::shortcut_policy::GLOBAL.len()];
            slots[slot] = Some((999, crate::shortcut_policy::Chord { key, modifiers: 0 }));
            shortcut_registry::fixture_attached(&state, slots);
            let mut fired = Vec::new();
            for id in [998, 999] {
                dispatch_with(
                    owner.0,
                    &state,
                    WM_HOTKEY,
                    WPARAM(id),
                    LPARAM((key as isize) << 16),
                    |c| fired.push(c),
                );
            }
            assert_eq!(fired, vec![command]);
            assert!(!IsWindowVisible(owner.0).as_bool());
        }
        shortcut_registry::close(owner.0, &state);
    }
}
