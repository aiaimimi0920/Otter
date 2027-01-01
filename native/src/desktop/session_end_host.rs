//! Host wrapper adapting `desktop::State` to `otter_desktop_kit::session_end::dispatch_control`.
pub(super) use otter_desktop_kit::session_end::{
    blocks_input, dispatch_active, with_owner, with_query, Control,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};

pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &super::State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    otter_desktop_kit::session_end::dispatch_control(
        hwnd,
        &state.session_end,
        &state.session_end_reason,
        msg,
        wp,
        lp,
    )
}
