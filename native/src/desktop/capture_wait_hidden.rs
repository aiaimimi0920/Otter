//! Quick region capture only pumps messages, without flashing a wait dialog; the original task owner still reclaims cancellation/exit uniformly.
use super::*;
use windows::Win32::System::Threading::INFINITE;

pub(super) unsafe fn run(owner: HWND, input: &Common) -> Result<(), String> {
    let template = layout::template();
    let window = crate::desktop::Window(
        CreateDialogIndirectParamW(
            None,
            template.as_ptr().cast(),
            Some(owner),
            Some(raw_procedure),
            LPARAM(input as *const _ as isize),
        )
        .map_err(|error| error.to_string())?,
    );
    let mut message = MSG::default();
    while !input.has_result() && IsWindow(Some(window.0)).as_bool() {
        // Collect messages before borrowing thread handles; Peek/Dispatch may reenter, so retain no task borrow across them.
        if PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                PostQuitMessage(message.wParam.0 as i32);
                input.drop_job();
                return Ok(());
            } else if message.message == WM_KEYDOWN && message.wParam.0 == 0x1b {
                cancel(window.0, input, None);
            } else {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        // Collect results promptly even with continuous input messages; do not wait for the queue to become completely idle.
        poll(window.0, input);
        if input.has_result() || !IsWindow(Some(window.0)).as_bool() {
            break;
        }
        let handle = input
            .completion_handle()
            .ok_or("Capture wait lost its pending worker")?;
        // This wait dispatches no window messages; end handle borrows before the next Peek while Input retains task ownership.
        if MsgWaitForMultipleObjectsEx(Some(&[handle]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
            == WAIT_FAILED
        {
            return Err(windows::core::Error::from_win32().to_string());
        }
    }
    Ok(())
}
