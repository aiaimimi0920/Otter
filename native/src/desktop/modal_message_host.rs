//! Host wiring for modal_message: binds the headless toast fallback to silent_capture_toast.
pub(in crate::desktop) use otter_desktop_kit::modal_message::{show_details, Text};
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

#[cfg(all(test, not(feature = "scoped-tests")))]
#[test]
fn startup_routes_first_ownerless_kit_notice_without_a_host_dialog() {
    use super::silent_capture_toast as toast;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK};

    struct Cleanup;
    impl Drop for Cleanup {
        fn drop(&mut self) {
            unsafe { toast::shutdown() };
        }
    }
    let _cleanup = Cleanup;
    super::settings_startup::Loaded {
        source: None,
        default_target: None,
    }
    .install_startup_ui()
    .unwrap();
    // Call the library directly, as capture and preferences do before host show().
    let result = unsafe {
        otter_desktop_kit::modal_message::show(
            None,
            "fixture body",
            "Otter test",
            MB_OK | MB_ICONWARNING,
        )
    };
    assert_eq!(result.0, 0);
    toast::TOAST.with_borrow(|state| {
        assert!(!state.hwnd.is_invalid());
        assert_eq!(state.tone, toast::Tone::Warning);
        assert_eq!(state.title, "Otter test");
        assert_eq!(state.subtitle, "fixture body");
        assert!(matches!(state.action, toast::Action::None));
    });
}
