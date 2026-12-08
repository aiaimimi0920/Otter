//! Opt-in observation of an operator's ordinary menu selection and pointer drags.
use super::Application;
use crate::desktop::image::Image;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(super) unsafe fn observe(
    app: &mut Application,
    hwnd: HWND,
    images: &[Image; 2],
) -> Result<(), String> {
    let compare = crate::ui_text::text("compare-art-result");
    // The test owns this one synthetic pin; never activate it or register global hotkeys.
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    println!("OTTER_IMAGE_COMPARE_READY right-click the magenta test pin, choose {compare}; drag and release left, then right.");
    let deadline = Instant::now() + Duration::from_secs(110);
    let mut left = None;
    let mut compared = false;
    let mut message = MSG::default();
    while Instant::now() < deadline {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return Err("foreground fixture quit before both drags".into());
            }
            app.dispatch_local_message(&message);
            app.process_context_menu();
            app.pending_windows(true)
                .map_err(|error| error.to_string())?;
            if !IsWindow(Some(hwnd)).as_bool() {
                return Err("foreground fixture pin was closed".into());
            }
            if let Some((owner, split)) = app.pin_layout.foreground_wipe_split(images)? {
                compared = true;
                if split < 0.35 {
                    left = Some(owner);
                }
                if left == Some(owner) && split > 0.65 {
                    return Ok(());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    Err(if left.is_some() {
        "foreground A/B timed out before the right drag was released"
    } else if compared {
        "foreground A/B timed out before the left drag was released"
    } else {
        "foreground A/B timed out before observing an active comparison window"
    }
    .into())
}
