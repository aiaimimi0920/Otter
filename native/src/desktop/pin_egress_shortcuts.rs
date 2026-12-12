//! User-triggered pixel egress sits before menu transitions that could discard a redaction draft.
use super::{
    display_snapshot, file_dialog, loom_mcp_push_dialog, pin_egress_ocr,
    pin_palette_source::{Evidence, Source},
    pin_print_dialog, translation_layer, State,
};
use crate::{loom_mcp_context_client::Target, ui_text::text as tr};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{E_FAIL, HWND, LPARAM},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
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
    // Only the Surface replaced by a current in-image translation can be
    // omitted; the output compositor bakes that replacement into the pixels.
    canvas.extension_views.as_ref().is_none_or(|views| {
        views.is_empty()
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
            if id == PRINT {
                "pin-print-failure"
            } else {
                "pin-mcp-failure"
            }
        })
    } else if state.canvas.borrow().pinned
        && !state.click.active()
        && !state.group_hidden.get()
        && super::capture_input::exclusive_available(state)
    {
        Some("pin-egress-unavailable")
    } else {
        None
    };
    if let Some(message) = notice.filter(|_| state.lifetime.owns(hwnd)) {
        let title = if id == PRINT {
            "pin-print-title"
        } else {
            "pin-mcp-title"
        };
        let _ = super::extension_notices::show(hwnd, state, None, tr(title), tr(message));
    }
    true
}

unsafe fn open(hwnd: HWND, state: &State, id: usize) -> Result<()> {
    let Some((source, evidence)) = Source::capture_display(state) else {
        return Err(E_FAIL.into());
    };
    let private = state.force_redaction();
    if id == PUSH && private {
        if !super::sensitive_review::confirm(hwnd, state)? {
            return Ok(());
        }
        if !state.force_redaction() || !eligible(state) || !current(hwnd, state, &evidence) {
            return Err(E_FAIL.into());
        }
    }
    let Some(_guard) = file_dialog::Guard::begin(&state.file_dialog) else {
        return Err(E_FAIL.into());
    };
    let visible = || current(hwnd, state, &evidence);
    if id == PRINT {
        return pin_print_dialog::open(hwnd, &state.pin_print_worker, source, &visible);
    }
    // No original text reaches the UI or the POST in forced-redaction mode,
    // even if the disabled checkbox later receives an injected checked state.
    let ocr = shareable_ocr(state);
    let profile = super::drag_input::profile().map_err(|_| Error::from(E_FAIL))?;
    let selected = || {
        let authorization = state.authorization.borrow();
        authorization
            .connected
            .then(|| {
                authorization
                    .origin
                    .clone()
                    .zip(authorization.loom_id.clone())
            })
            .flatten()
    };
    let initial = selected();
    let current = |target: Option<&Target>| {
        visible()
            && private == state.force_redaction()
            && initial == selected()
            && target.is_none_or(|t| {
                (ocr.is_none() || ocr == shareable_ocr(state))
                    && (t.local()
                        || initial
                            .as_ref()
                            .is_some_and(|(origin, id)| origin == t.origin() && id == t.loom_id()))
            })
    };
    loom_mcp_push_dialog::open(
        hwnd,
        &state.loom_mcp_worker,
        source,
        ocr.clone(),
        profile,
        initial.clone(),
        &current,
    )
}
pub(super) fn shareable_ocr(state: &State) -> Option<zeroize::Zeroizing<String>> {
    if state.force_redaction() {
        None
    } else {
        pin_egress_ocr::Proof::text(state)
    }
}

pub(super) unsafe fn key(hwnd: HWND, state: &State, key: u32, lp: LPARAM) -> bool {
    let held = |k: VIRTUAL_KEY| GetKeyState(i32::from(k.0)) < 0;
    let Some(id) = shortcut(key, held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU)) else {
        return false;
    };
    if lp.0 & (1 << 30) == 0 {
        command(hwnd, state, id);
    }
    true
}

fn shortcut(key: u32, ctrl: bool, shift: bool, alt: bool) -> Option<usize> {
    match (key, ctrl, shift, alt) {
        (0x50, true, false, false) => Some(PRINT),
        (0x4c, true, true, false) => Some(PUSH),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pin_print_and_push_shortcuts_only_claim_exact_modifiers() {
        assert_eq!(shortcut(0x50, true, false, false), Some(PRINT));
        assert_eq!(shortcut(0x4c, true, true, false), Some(PUSH));
        for (key, ctrl, shift, alt) in [
            (0x50, false, false, false),
            (0x50, true, true, false),
            (0x4c, true, false, false),
            (0x4c, true, true, true),
            (0x09, true, false, false),
        ] {
            assert_eq!(shortcut(key, ctrl, shift, alt), None);
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "pin_egress_shortcut_window_tests.rs"]
mod window_tests;
