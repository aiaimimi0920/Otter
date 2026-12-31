//! Opt-in observation of an operator dragging the divider on the original Art host.
use super::Application;
use crate::desktop::image::Image;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::GetCapture;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindow, PeekMessageW, ShowWindow, MSG, PM_REMOVE, SW_SHOWNOACTIVATE, WM_QUIT,
};

pub(super) unsafe fn observe(
    app: &mut Application,
    hwnd: HWND,
    images: &[Image; 2],
) -> Result<(), String> {
    // The test owns this one synthetic pin; never activate it or register global hotkeys.
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    println!("OTTER_IMAGE_COMPARE_READY Drag the divider inside the A/B Art pin and release left, then right.");
    let deadline = Instant::now() + Duration::from_secs(110);
    let mut left = false;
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
            let state = &app
                .documents
                .iter()
                .find(|doc| doc.window.0 == hwnd)
                .ok_or("foreground fixture pin owner was removed")?
                .state;
            let results = state.execution_results.borrow();
            let pair = results
                .current_wipe_frames(state)
                .ok_or("committed A/B pair was retired")?;
            if !pair
                .iter()
                .zip(images)
                .all(|(a, b)| a.pixels.same_storage(&b.pixels))
            {
                return Err("Art pin did not retain both preview pixel buffers".into());
            }
            if GetCapture() != hwnd && !state.pin_image_wipe.dragging() {
                let split = state.pin_image_wipe.split();
                left |= split < 0.35;
                if left && split > 0.65 {
                    return Ok(());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    Err(if left {
        "foreground A/B timed out before the right drag was released"
    } else {
        "foreground A/B timed out before the Art pin divider was dragged left"
    }
    .into())
}
