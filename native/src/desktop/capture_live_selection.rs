//! Pre-freeze identity snapshots and selection delivery for Live; never rediscover sources by title or silently capture the desktop after window failure.
use super::Request;
use crate::live_window_target::{region::Crop, Target};
use windows::{
    core::{Error, Result},
    Win32::{Foundation::*, System::Threading::GetCurrentProcessId, UI::WindowsAndMessaging::*},
};

struct Candidate {
    target: Target,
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
            if length <= 0
                || ignored_class(&String::from_utf16_lossy(&name[..length as usize]))
                || style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)
                    == WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0
            {
                continue;
            }
        }
        let Ok(target) = Target::bind(hwnd) else {
            continue;
        };
        let Ok(bounds) = target.frame_bounds() else {
            continue;
        };
        candidates.push(Candidate { target, bounds });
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
    if !whole && prior_occludes {
        crate::capture_target::Target::resolve(screen)
            .map_err(|error| Error::new(E_FAIL, format!("Invalid Live target: {error:?}")))?;
        return Ok(Request::Region(screen));
    }
    let Some(candidate) = selected else {
        if whole {
            return Err(Error::new(E_ABORT, "Selected Live window unavailable"));
        }
        crate::capture_target::Target::resolve(screen)
            .map_err(|error| Error::new(E_FAIL, format!("Invalid Live target: {error:?}")))?;
        return Ok(Request::Region(screen));
    };
    // Movement/resize/closure during selection must not reinterpret the same screen RECT; the user should select again.
    if candidate.target.frame_bounds()? != candidate.bounds {
        return Err(Error::new(E_ABORT, "Live source moved during selection"));
    }
    if whole || candidate.bounds == screen {
        return Ok(Request::Window(candidate.target, None));
    }
    let crop = Crop::from_screen(candidate.bounds, screen)?;
    Ok(Request::WindowRegion(candidate.target, crop, None))
}
pub(super) fn select() -> Result<Option<Request>> {
    let candidates = snapshot()?;
    let rectangles = candidates
        .iter()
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
