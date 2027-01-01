//! Host wiring for modal_message: binds the headless toast fallback to silent_capture_toast.
pub(in crate::desktop) use otter_desktop_kit::modal_message::{show_details, Text, BODY_EDIT_ID};
use std::sync::Once;
use windows::Win32::Foundation::{E_ABORT, HWND};
use windows::Win32::UI::WindowsAndMessaging::{MESSAGEBOX_RESULT, MESSAGEBOX_STYLE};

unsafe fn headless_toast(
    owner: Option<HWND>,
    is_info: bool,
    caption: String,
    body: String,
) -> windows::core::Result<()> {
    use super::silent_capture_toast as toast;
    // Tray and background actions have no visible parent. Never displace a
    // staged capture or its actionable recovery button.
    if toast::TOAST.with_borrow(|t| t.staged.is_some() || !matches!(t.action, toast::Action::None))
    {
        return Err(E_ABORT.into());
    }
    toast::show(
        owner.unwrap_or_default(),
        Some(toast::cursor()),
        if is_info {
            toast::Tone::Success
        } else {
            toast::Tone::Warning
        },
        caption,
        body,
        toast::Action::None,
        Some(5000),
    )
}

pub(in crate::desktop) fn ensure_headless_notice() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        otter_desktop_kit::modal_message::install_headless_notice(headless_toast);
    });
}

pub(in crate::desktop) unsafe fn show<T: Text, C: Text>(
    owner: Option<HWND>,
    text: T,
    caption: C,
    style: MESSAGEBOX_STYLE,
) -> MESSAGEBOX_RESULT {
    ensure_headless_notice();
    otter_desktop_kit::modal_message::show(owner, text, caption, style)
}
