//! Pre-freeze identity snapshots and selection delivery for Live; never rediscover sources by title or silently capture the desktop after window failure.
use super::Request;
use crate::live_window_target::{region::Crop, Target};
use windows::core::{Error, Result};
#[cfg(test)]
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_INVALIDARG, HWND, RECT};
use windows::Win32::System::Threading::GetCurrentProcessId;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
    LWA_ALPHA, SWP_NOACTIVATE, SWP_NOZORDER, WS_POPUP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetDesktopWindow, GetShellWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
    GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
};

struct Candidate {
    // None blocks a drag from binding an obscured background window, but cannot
    // itself be offered as a whole-window target.
    target: Option<Target>,
    bounds: RECT,
}
fn ignored_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "SHELLDLL_DefView"
            | "SysListView32"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "DV2ControlHost"
            | "Tooltip"
            | "ToolTips_Class32"
    )
}
fn screen_only(hwnd: HWND, class: &str, style: u32) -> bool {
    matches!(class, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
        || style & WS_EX_TOOLWINDOW.0 != 0
        || (style & WS_EX_LAYERED.0 != 0
            && crate::live_window_target::snapshot::Layered::read(hwnd).is_err())
}
fn snapshot() -> Result<Vec<Candidate>> {
    let mut candidates = Vec::new();
    for hwnd in super::super::super::capture_windows::handles()? {
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process == 0
                || process == GetCurrentProcessId()
                || hwnd == GetShellWindow()
                || hwnd == GetDesktopWindow()
            {
                continue;
            }
            let mut name = [0u16; 256];
            let length = GetClassNameW(hwnd, &mut name);
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let class = String::from_utf16_lossy(&name[..length.max(0) as usize]);
            if screen_only(hwnd, &class, style) {
                if let Some(bounds) = super::super::super::capture_windows::eligible_bounds(hwnd) {
                    candidates.push(Candidate {
                        target: None,
                        bounds,
                    });
                }
                continue;
            }
            if length <= 0 || ignored_class(&class) {
                continue;
            }
        }
        let Ok(target) = Target::bind(hwnd) else {
            continue;
        };
        let Ok(bounds) = target.frame_bounds() else {
            continue;
        };
        candidates.push(Candidate {
            target: Some(target),
            bounds,
        });
    }
    Ok(candidates)
}
fn contains(outer: RECT, inner: RECT) -> bool {
    inner.right > inner.left
        && inner.bottom > inner.top
        && inner.left >= outer.left
        && inner.top >= outer.top
        && inner.right <= outer.right
        && inner.bottom <= outer.bottom
}
fn intersects(a: RECT, b: RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}
fn resolve(candidates: Vec<Candidate>, screen: RECT, whole: bool) -> Result<Request> {
    let mut prior_occludes = false;
    let mut selected = None;
    for candidate in candidates {
        if candidate.target.is_none() {
            if !whole && intersects(candidate.bounds, screen) {
                prior_occludes = true;
                break;
            }
            continue;
        }
        if contains(candidate.bounds, screen) {
            selected = Some(candidate);
            break;
        }
        if intersects(candidate.bounds, screen) {
            prior_occludes = true;
        }
    }
    // If a higher-Z foreground window partially overlaps a dragged region (`!whole`), never bind an occluded
    // background window behind it (which would capture/hide/control the wrong window); capture the visible screen region instead.
    let Some(Candidate {
        target: Some(target),
        bounds,
    }) = selected.filter(|_| whole || !prior_occludes)
    else {
        if whole {
            return Err(Error::new(
                E_ABORT,
                crate::ui_text::text("action-live-source-closed"),
            ));
        }
        crate::capture_target::Target::resolve(screen).map_err(|error| match error {
            crate::capture_target::Error::CrossMonitor => Error::new(
                E_INVALIDARG,
                crate::ui_text::text("action-live-cross-monitor"),
            ),
            _ => Error::new(E_FAIL, format!("Invalid Live target: {error:?}")),
        })?;
        return Ok(Request::Region(screen));
    };
    // Movement/resize/closure during selection must not reinterpret the same screen RECT; the user should select again.
    if target
        .frame_bounds()
        .map_err(|_| Error::new(E_ABORT, crate::ui_text::text("action-live-source-closed")))?
        != bounds
    {
        return Err(Error::new(E_ABORT, "Live source moved during selection"));
    }
    if whole || bounds == screen {
        return Ok(Request::Window(target, None));
    }
    let crop = Crop::from_screen(bounds, screen)?;
    Ok(Request::WindowRegion(target, crop, None))
}
pub(super) fn select() -> Result<Option<Request>> {
    let candidates = snapshot()?;
    let rectangles = candidates
        .iter()
        .filter(|candidate| candidate.target.is_some())
        .map(|candidate| candidate.bounds)
        .collect();
    let frame = super::super::super::capture::virtual_desktop()?;
    let selected =
        super::super::super::capture_region::select_live(frame.image, frame.origin, rectangles)?;
    selected
        .map(|(screen, whole)| resolve(candidates, screen, whole))
        .transpose()
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "capture_live_selection_tests.rs"]
mod tests;
