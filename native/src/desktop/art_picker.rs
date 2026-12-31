//! Source-bound catalog selection for Shift+1; enqueue one creation intent, without creating windows, networking, or changing sources inside the dialog.
use crate::desktop::foundation::*;
use crate::desktop::{self, capability_job::Loaded, State};
use crate::win_prelude::windowsandmessaging::*;
use std::rc::Rc;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
#[path = "art_picker_dialog.rs"]
pub(in crate::desktop) mod dialog;
#[path = "art_picker_model.rs"]
pub(in crate::desktop) mod model;
pub(in crate::desktop) use model::{Request, Route};
#[cfg(test)]
#[path = "art_picker_tests.rs"]
pub(in crate::desktop) mod tests;

fn chord(message: u32, key: usize, control: bool, shift: bool, alt: bool, win: bool) -> bool {
    message == WM_KEYDOWN && key == 0x31 && shift && !control && !alt && !win
}
fn key_state(
    message: u32,
    key: usize,
    digit_one: bool,
    control: bool,
    shift: bool,
    alt: bool,
    win: bool,
) -> bool {
    // Some IMEs deliver Shift+1 as full-width punctuation to the host; consume only that genuinely simultaneous chord.
    // Do not handle WM_CHAR/VK_PROCESSKEY or change the standard EDIT's IME message pipeline.
    let ime_digit = message == WM_IME_CHAR && matches!(key, 0x21 | 0xff01) && digit_one;
    chord(
        if ime_digit { WM_KEYDOWN } else { message },
        if ime_digit { 0x31 } else { key },
        control,
        shift,
        alt,
        win,
    )
}
pub(in crate::desktop) unsafe fn key(message: u32, wp: WPARAM) -> bool {
    key_state(
        message,
        wp.0,
        GetKeyState(0x31) < 0,
        GetKeyState(VK_CONTROL.0 as i32) < 0,
        GetKeyState(VK_SHIFT.0 as i32) < 0,
        GetKeyState(VK_MENU.0 as i32) < 0,
        GetKeyState(VK_LWIN.0 as i32) < 0 || GetKeyState(VK_RWIN.0 as i32) < 0,
    )
}
pub(in crate::desktop) fn available(state: &State) -> bool {
    let canvas = state.canvas.borrow();
    !state.session_end.paused()
        && !state.exit_requested.get()
        && !state.group_locked.get()
        && !state.group_hidden.get()
        && desktop::capture_input::exclusive_available(state)
        && canvas.minified.is_none()
        && (canvas.image.is_some() || state.is_art())
}
pub(in crate::desktop) unsafe fn owns(hwnd: HWND, state: &State) -> bool {
    state.lifetime.owns(hwnd)
        && IsWindow(Some(hwnd)).as_bool()
        && GetWindowLongPtrW(hwnd, GWLP_USERDATA) == state as *const State as isize
}
pub(in crate::desktop) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    if !key(msg, wp) {
        return None;
    }
    if lp.0 & (1 << 30) == 0
        && owns(hwnd, state)
        && available(state)
        && state.art_request.borrow().is_none()
    {
        if let Err(error) = choose(hwnd, state, |snapshot| dialog::show(hwnd, state, snapshot)) {
            if owns(hwnd, state) {
                crate::desktop::modal_message::show(
                    Some(hwnd),
                    &windows::core::HSTRING::from(crate::ui_text::format(
                        "art-picker-add-failed",
                        &[("error", error.to_string().into())],
                    )),
                    windows::core::w!("Otter"),
                    MB_OK | MB_ICONWARNING,
                );
            }
        }
    }
    Some(LRESULT(0))
}
pub(in crate::desktop) unsafe fn choose(
    hwnd: HWND,
    state: &State,
    show: impl FnOnce(&model::Snapshot) -> Result<dialog::Outcome>,
) -> Result<()> {
    desktop::menu_transition::prepare(hwnd, state)?;
    if !owns(hwnd, state) || !available(state) {
        return Ok(());
    }
    let mut snapshot = model::Snapshot::capture(hwnd, state);
    let flag = state.file_dialog.clone();
    let Some(guard) = desktop::file_dialog::Guard::begin(&flag) else {
        return Ok(());
    };
    let outcome = show(&snapshot)?;
    drop(guard);
    outcome.bind(&mut snapshot.catalog);
    if !snapshot.current(hwnd, state) || !available(state) {
        return Ok(());
    }
    match outcome {
        dialog::Outcome::Cancel => (),
        dialog::Outcome::Settings => desktop::device_authorization_ui::execute(
            hwnd,
            state,
            desktop::device_authorization_ui::SELECT,
        )?,
        dialog::Outcome::Select(index) | dialog::Outcome::Updated(index, _) => {
            if let Some(request) = snapshot.request(index, state) {
                request.queue(hwnd, state)?;
            }
        }
    }
    Ok(())
}
