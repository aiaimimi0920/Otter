//! User-triggered pixel egress sits before menu transitions that could discard a redaction draft.
use super::{
    display_snapshot, file_dialog, pin_egress_ocr,
    pin_palette_source::{Evidence, Source},
    pin_print_dialog, translation_layer, State,
};
use crate::shortcut_policy::{Chord, ALT, CTRL, SHIFT};
use crate::ui_text::text as tr;
use windows::core::Result;
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::IsIconic;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EnumThreadWindows, GetDlgItem, GetWindow, IsWindowVisible, KillTimer,
    PostMessageW, SendMessageW, SetTimer, ShowWindow, GW_OWNER, MSG, SW_SHOW, WM_CLOSE, WM_KEYDOWN,
};

pub(super) const PRINT: usize = 0x2360;
pub(super) const PUSH: usize = 0x2361;

pub(super) fn eligible(state: &State) -> bool {
    !state.pin_locked.get()
        && display_snapshot::static_pin_ready(state)
        && Source::display_available(state)
        && overlays_composited(state)
}

pub(super) fn overlays_composited(state: &State) -> bool {
    let canvas = state.canvas.borrow();
    // The extension pump binds an empty view set even for a fresh screenshot.
    // Local OCR selection needs no extra pixels. Other suppressed surfaces
    // require a current in-image translation baked by the output compositor.
    canvas.extension_views.as_ref().is_none_or(|views| {
        views.is_empty_or_local_ocr()
            || (views.all_surfaces_suppressed()
                && translation_layer::visible(&canvas, None).is_some())
    })
}

unsafe fn current(hwnd: HWND, state: &State, evidence: &Evidence) -> bool {
    state.lifetime.owns(hwnd)
        && !IsIconic(hwnd).as_bool()
        && !state.pin_locked.get()
        && !state.group_locked.get()
        && !state.is_art()
        && state.inline_text.borrow().is_none()
        && overlays_composited(state)
        && evidence.current(state)
}

pub(super) unsafe fn command(hwnd: HWND, state: &State, id: usize) -> bool {
    if !matches!(id, PRINT | PUSH) {
        return false;
    }
    if !state.lifetime.owns(hwnd) || IsIconic(hwnd).as_bool() {
        return true;
    }
    let notice = if eligible(state) {
        open(hwnd, state, id).err().map(|error| {
            eprintln!("native-pin-egress: command={id:#x} code={:?}", error.code());
            dispatch_failure(id)
        })
    } else if state.canvas.borrow().pinned
        && !state.click.active()
        && !state.group_hidden.get()
        && super::capture_input::exclusive_available(state)
    {
        Some(if id == PUSH {
            "pointer-not-ready"
        } else {
            "pin-egress-unavailable"
        })
    } else {
        None
    };
    if let Some(message) = notice.filter(|_| state.lifetime.owns(hwnd)) {
        let title = if id == PRINT {
            "pin-print-title"
        } else {
            "pin-mcp-menu"
        };
        let _ = super::extension_notices::show(hwnd, state, None, tr(title), tr(message));
    }
    true
}

fn dispatch_failure(id: usize) -> &'static str {
    if id == PRINT {
        "pin-print-failure"
    } else {
        "pointer-not-sent"
    }
}
unsafe fn open(hwnd: HWND, state: &State, id: usize) -> Result<()> {
    let Some((source, evidence)) = Source::capture_display(state) else {
        return Err(E_FAIL.into());
    };
    if id == PUSH {
        return state.loom_mcp_worker.request(hwnd, evidence);
    }
    let Some(_guard) = file_dialog::Guard::begin(&state.file_dialog) else {
        return Err(E_FAIL.into());
    };
    pin_print_dialog::open(hwnd, &state.pin_print_worker, source, &|| {
        current(hwnd, state, &evidence)
    })
}
pub(super) fn shareable_ocr(state: &State) -> Option<zeroize::Zeroizing<String>> {
    if state.force_redaction() {
        None
    } else {
        pin_egress_ocr::Proof::text(state)
    }
}

pub(super) unsafe fn pressed(key: u32) -> Option<Chord> {
    let held = |k: VIRTUAL_KEY| GetKeyState(i32::from(k.0)) < 0;
    if held(VK_LWIN) || held(VK_RWIN) {
        return None;
    }
    let modifiers = [(VK_MENU, ALT), (VK_CONTROL, CTRL), (VK_SHIFT, SHIFT)]
        .into_iter()
        .filter(|(key, _)| held(*key))
        .fold(0, |bits, (_, bit)| bits | bit);
    Some(Chord {
        key: key.try_into().ok()?,
        modifiers,
    })
}

// Pin windows and direct editor-strip buttons must use the same policy.
pub(super) unsafe fn key(hwnd: HWND, state: &State, pressed: Chord, lp: LPARAM) -> bool {
    let id = if pressed
        == (Chord {
            key: b'P',
            modifiers: CTRL,
        }) {
        PRINT
    } else if state.shortcut_policy.borrow().chord("pin.copy-mcp") == Some(pressed)
        && state.canvas.borrow().pinned
        && !state.group_locked.get()
        && !state.group_hidden.get()
    {
        PUSH
    } else {
        return false;
    };
    if lp.0 & (1 << 30) == 0 {
        command(hwnd, state, id);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_pin_reports_not_sent_without_queueing_a_pointer() {
        let state = State::new(None, true).unwrap();
        let result = unsafe { open(HWND::default(), &state, PUSH) };
        assert_eq!(
            result.err().map(|_| dispatch_failure(PUSH)),
            Some("pointer-not-sent")
        );
        assert!(!state.loom_mcp_worker.requested());
    }
    #[test]
    fn pin_print_and_configured_mcp_only_claim_exact_modifiers() {
        let state = State::new(None, true).unwrap();
        let claims = |key_code, modifiers| unsafe {
            key(
                HWND::default(),
                &state,
                Chord {
                    key: key_code,
                    modifiers,
                },
                LPARAM(1 << 30),
            )
        };
        assert!(claims(b'P', CTRL));
        assert!(!claims(b'L', CTRL | SHIFT));
        state.shortcut_policy.borrow_mut().set_chord(
            "pin.copy-mcp",
            Some(Chord {
                key: b'K',
                modifiers: CTRL | SHIFT,
            }),
        );
        assert!(claims(b'K', CTRL | SHIFT));
        for (k, modifiers) in [
            (b'P', 0),
            (b'P', CTRL | SHIFT),
            (b'K', CTRL),
            (b'K', CTRL | SHIFT | ALT),
            (9, CTRL),
            (b'L', CTRL | SHIFT),
        ] {
            assert!(!claims(k, modifiers));
        }
        state.group_locked.set(true);
        assert!(!claims(b'K', CTRL | SHIFT));
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "pin_egress_shortcut_window_tests.rs"]
mod window_tests;
