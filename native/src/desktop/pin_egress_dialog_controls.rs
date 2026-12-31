//! Win32 child-control accessors for frozen-pixel egress modals.
use super::pin_egress_dialog::{PREVIEW, STATUS};
use super::pin_egress_dialog_proc::header_of;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, SendMessageW, SetDlgItemTextW, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT,
    CB_SETCURSEL,
};

pub(super) unsafe fn checked(hwnd: HWND, id: u16) -> bool {
    header_of(hwnd)
        .and_then(|h| h.check_state(id))
        .unwrap_or(false)
}
pub(super) unsafe fn set_checked(hwnd: HWND, id: u16, value: bool) {
    if let Some(header) = header_of(hwnd) {
        if header.set_check(id, value) {
            if let Ok(ctl) = GetDlgItem(Some(hwnd), id.into()) {
                let _ = InvalidateRect(Some(ctl), None, false);
            }
        }
    }
}
pub(super) unsafe fn segment(hwnd: HWND, group: u16) -> usize {
    header_of(hwnd)
        .and_then(|h| h.segment_index(group))
        .unwrap_or(0)
}
pub(super) unsafe fn set_segment(hwnd: HWND, group: u16, index: usize) {
    if let Some(header) = header_of(hwnd) {
        for id in header.set_segment(group, index) {
            if let Ok(ctl) = GetDlgItem(Some(hwnd), id.into()) {
                let _ = InvalidateRect(Some(ctl), None, false);
            }
        }
    }
}
pub(super) unsafe fn send(hwnd: HWND, id: u16, message: u32, wp: usize, lp: isize) -> isize {
    GetDlgItem(Some(hwnd), id.into()).map_or(-1, |ctl| {
        SendMessageW(ctl, message, Some(WPARAM(wp)), Some(LPARAM(lp))).0
    })
}
pub(super) unsafe fn select(hwnd: HWND, id: u16, index: usize) {
    send(hwnd, id, CB_SETCURSEL, index, 0);
}
pub(super) unsafe fn index(hwnd: HWND, id: u16) -> Option<usize> {
    send(hwnd, id, CB_GETCURSEL, 0, 0).try_into().ok()
}
pub(super) unsafe fn options(
    hwnd: HWND,
    id: u16,
    values: impl IntoIterator<Item = impl AsRef<str>>,
) {
    send(hwnd, id, CB_RESETCONTENT, 0, 0);
    for value in values {
        let wide = HSTRING::from(value.as_ref());
        send(hwnd, id, CB_ADDSTRING, 0, wide.as_ptr() as isize);
    }
    select(hwnd, id, 0);
}
pub(super) unsafe fn failure(hwnd: HWND, label: &str) {
    set_label(hwnd, STATUS, label, true);
}
pub(super) unsafe fn value(hwnd: HWND, id: u16, label: &str) {
    set_label(hwnd, id, label, false);
}
unsafe fn set_label(hwnd: HWND, id: u16, label: &str, failed: bool) {
    if id == STATUS {
        if let Some(header) = header_of(hwnd) {
            header.status_error.set(failed);
        }
    }
    let label = HSTRING::from(label);
    let _ = SetDlgItemTextW(hwnd, id.into(), PCWSTR(label.as_ptr()));
}
pub(super) unsafe fn enable(hwnd: HWND, id: u16, enabled: bool) {
    if let Ok(ctl) = GetDlgItem(Some(hwnd), id.into()) {
        let _ = EnableWindow(ctl, enabled);
    }
}
pub(super) unsafe fn redraw(hwnd: HWND) {
    if let Ok(ctl) = GetDlgItem(Some(hwnd), PREVIEW.into()) {
        let _ = InvalidateRect(Some(ctl), None, false);
    }
}
