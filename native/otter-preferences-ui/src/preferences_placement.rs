//! Tray-adjacent placement and work-area DPI fitting for the fixed-size Preferences window.
use super::preferences_theme::px;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, GetWindowRect, IsIconic, IsWindowVisible, SM_CXSCREEN,
    SM_CYSCREEN,
};

pub(super) use otter_core::preferences_model::placement::fit_dpi;
use otter_core::preferences_model::placement::place_near_anchor;

pub(super) unsafe fn initial_bounds(
    owner: HWND,
    anchor: Option<POINT>,
    width: i32,
    height: i32,
) -> (i32, i32, i32, i32, u32) {
    let mut rc = RECT::default();
    let centered = anchor.is_none()
        && !owner.0.is_null()
        && IsWindowVisible(owner).as_bool()
        && !IsIconic(owner).as_bool()
        && GetWindowRect(owner, &mut rc).is_ok();
    let mut pt = anchor.unwrap_or_default();
    let monitor = if centered {
        MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST)
    } else {
        if anchor.is_none() {
            let _ = GetCursorPos(&mut pt);
        }
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    };
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let work = if GetMonitorInfoW(monitor, &mut mi).as_bool() {
        mi.rcWork
    } else {
        RECT {
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
            ..Default::default()
        }
    };
    let (mut dx, mut dy) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    let dpi = fit_dpi(dx, work, width, height);
    let (w, h) = (px(dpi, width), px(dpi, height));
    let margin = px(dpi, 12)
        .min(((work.right - work.left - w) / 2).max(0))
        .min(((work.bottom - work.top - h) / 2).max(0));
    let (x, y) = if centered {
        let axis = |start: i32, end: i32, lower: i32, upper: i32, dim: i32| {
            ((start + end - dim) / 2)
                .clamp(lower + margin, (upper - dim - margin).max(lower + margin))
        };
        (
            axis(rc.left, rc.right, work.left, work.right, w),
            axis(rc.top, rc.bottom, work.top, work.bottom, h),
        )
    } else {
        place_near_anchor(pt, work, w, h, margin)
    };
    (x, y, w, h, dpi)
}
