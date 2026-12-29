//! Clipboard and notification delivery for an already accepted pin OCR result.
use super::{clipboard, silent_capture_toast, Action, Evidence, Mode, State, Tone};
use windows::Win32::{
    Foundation::HWND, System::DataExchange::GetClipboardSequenceNumber,
    UI::WindowsAndMessaging::IsWindow,
};

/// Check the sequence *inside* the clipboard transaction, before clearing it. The post-clear
/// revalidation checks the target only, since our own write changes the sequence too.
pub(in crate::desktop) unsafe fn copy_guarded(
    hwnd: HWND,
    text: &str,
    expected_sequence: u32,
    sequence: impl FnOnce() -> u32,
    valid: impl Fn() -> bool,
) -> Result<(), &'static str> {
    let mut changed = false;
    clipboard::copy_extension_text_guarded(
        hwnd,
        text,
        || {
            changed = expected_sequence != 0 && sequence() != expected_sequence;
            expected_sequence != 0 && !changed && valid()
        },
        &valid,
    )
    .map_err(|_| {
        if changed {
            "toast-ocr-clipboard-changed"
        } else {
            "toast-ocr-copy-failed"
        }
    })
}

pub(super) unsafe fn deliver_copy_result(
    hwnd: HWND,
    state: &State,
    evidence: &Evidence,
    full_text: &str,
    expected_sequence: u32,
) {
    let trimmed = full_text.trim();
    if trimmed.is_empty() {
        let _ = silent_capture_toast::show(
            hwnd,
            None,
            Tone::Warning,
            crate::ui_text::text("toast-ocr-empty"),
            "",
            Action::None,
            Some(2400),
        );
        return;
    }
    let valid =
        || state.lifetime.owns(hwnd) && IsWindow(Some(hwnd)).as_bool() && evidence.current(state);
    let copied = copy_guarded(
        hwnd,
        trimmed,
        expected_sequence,
        || GetClipboardSequenceNumber(),
        &valid,
    );
    if !valid() {
        return;
    }
    if let Err(message) = copied {
        let _ = silent_capture_toast::show(
            hwnd,
            None,
            Tone::Warning,
            crate::ui_text::text(message),
            "",
            Action::None,
            Some(2400),
        );
        return;
    }
    let title = crate::ui_text::format(
        "toast-ocr-copied",
        &[("count", trimmed.chars().count().to_string().into())],
    );
    let _ = silent_capture_toast::show(
        hwnd,
        None,
        Tone::Success,
        title,
        super::super::silent_ocr_job::summarize(trimmed),
        Action::None,
        Some(2000),
    );
}

pub(super) unsafe fn show_warning(hwnd: HWND, state: &State, mode: Mode, message: &str) {
    match mode {
        Mode::Warm => {}
        Mode::Overlay | Mode::Copy { .. } => {
            let _ = silent_capture_toast::show(
                hwnd,
                None,
                Tone::Warning,
                message,
                "",
                Action::None,
                Some(3200),
            );
        }
        Mode::Mask => {
            let _ = super::super::extension_notices::show(
                hwnd,
                state,
                None,
                crate::ui_text::text("tool-auto-redact-sensitive"),
                message,
            );
        }
    }
}
