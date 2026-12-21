//! Tray-adjacent placement and work-area DPI fitting for the fixed-size Preferences window.
use super::preferences_theme::px;
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::*,
    },
};

pub(super) fn place_near_anchor(
    anchor: POINT,
    work: RECT,
    w: i32,
    h: i32,
    margin: i32,
) -> (i32, i32) {
    let min_x = work.left + margin;
    let max_x = (work.right - w - margin).max(min_x);
    let min_y = work.top + margin;
    let max_y = (work.bottom - h - margin).max(min_y);
    let mid_x = (work.left + work.right) / 2;
    let mid_y = (work.top + work.bottom) / 2;
    let raw_x = if anchor.x >= mid_x {
        anchor.x - w + 24
    } else {
        anchor.x - 24
    };
    let raw_y = if anchor.y >= mid_y {
        anchor.y - h - margin
    } else {
        anchor.y + margin
    };
    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

// Fit the fixed DIP layout to the actual target monitor, not a hidden tray owner.
pub(super) fn fit_dpi(dpi: u32, work: RECT, width: i32, height: i32) -> u32 {
    let fit = |size: i32, dip: i32| (size.max(0) as u64 * 96 / (dip + 24) as u64) as u32;
    dpi.min(fit(work.right - work.left, width))
        .min(fit(work.bottom - work.top, height))
        .max(48)
}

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

#[test]
fn preferences_scale_fits_short_work_area_and_keeps_full_dpi_when_possible() {
    use super::preferences_layout::{WIN_H, WIN_W};
    for requested in [96, 120, 144, 192] {
        for (width, height) in [(1920, 1040), (3840, 2120), (1280, 680), (800, 480)] {
            let work = RECT {
                left: -width,
                top: 0,
                right: 0,
                bottom: height,
            };
            let dpi = fit_dpi(requested, work, WIN_W, WIN_H);
            assert!(px(dpi, WIN_W) <= width && px(dpi, WIN_H) <= height);
            if width == 3840 {
                assert_eq!(dpi, requested);
            }
        }
    }
}
