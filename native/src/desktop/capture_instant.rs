//! Direct hotkeys skip the selector, not the ordinary capture worker or pin/shelf transaction.
use super::*;
use crate::{
    capture_last_region::Last,
    capture_loupe_layout::Bounds,
    desktop::{
        capture_boolean_mask_delivery::SelectedCapture,
        capture_monitors, capture_region,
        capture_window_clean::{self, WindowCaptureTarget},
        capture_windows, extension_notices, quick_access_actions,
    },
    ui_text::text,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, IntersectRect, MonitorFromPoint, MonitorFromRect, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
};

pub(in crate::desktop) const SCREEN: usize = 0x2376;
pub(in crate::desktop) const WINDOW: usize = 0x2377;
pub(in crate::desktop) const LAST: usize = 0x2378;
pub(in crate::desktop) fn is(command: usize) -> bool {
    matches!(command, SCREEN | WINDOW | LAST)
}
pub(in crate::desktop) fn normalize(command: usize) -> usize {
    if is(command) {
        NEW_PIN
    } else {
        command
    }
}
pub(super) enum Action {
    Done(Option<Delivery>),
    SelectRegion,
}

unsafe fn display(point: POINT) -> Result<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info).ok()?;
    Ok(info.rcMonitor)
}
fn restore(last: Option<&Last>, layout: &[Bounds]) -> Option<RECT> {
    // Interactive recall may clip a partial match. Without preview only exact topology is safe.
    let last = last.filter(|v| v.topology() == layout)?;
    let [left, top, right, bottom] = last.restore(layout)?;
    Some(RECT {
        left,
        top,
        right,
        bottom,
    })
}
unsafe fn foreground(hwnd: HWND) -> Option<(RECT, WindowCaptureTarget)> {
    let mut pid = 0;
    if GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid == 0 {
        return None;
    }
    let rect = capture_windows::eligible_bounds(hwnd)?;
    let full = capture_region::release::virtual_screen().ok()?;
    let mut visible = RECT::default();
    if !IntersectRect(&mut visible, &rect, &full).as_bool()
        || MonitorFromRect(&visible, MONITOR_DEFAULTTONULL).is_invalid()
    {
        return None;
    }
    let target =
        capture_window_clean::resolve_candidate(&[(rect, hwnd.0 as usize, pid)], full, visible)?;
    Some((visible, target))
}
fn with_fallback<T>(
    clean: bool,
    mut run: impl FnMut(bool) -> Result<Option<T>>,
    still_current: impl FnOnce() -> bool,
) -> Result<Option<T>> {
    match run(clean) {
        // None is user cancellation, not a reason to acquire a different image.
        Err(e) if clean && e.code() == E_FAIL && still_current() => run(false),
        other => other,
    }
}
unsafe fn notice(hwnd: HWND, state: &State, title: &str, message: &str) {
    if let Err(e) = extension_notices::show(hwnd, state, None, text(title), text(message)) {
        eprintln!("native-instant-notice: {}", e.code());
    }
}
pub(super) unsafe fn acquire(hwnd: HWND, state: &State, command: usize) -> Result<Action> {
    let intent = quick_access_actions::capture_preset(state, None).unwrap_or(Intent::Pin);
    let screen = match command {
        SCREEN => {
            let mut point = POINT::default();
            GetCursorPos(&mut point)?;
            display(point)?
        }
        LAST => {
            let layout = capture_monitors::snapshot().unwrap_or_default();
            let area = restore(state.capture_history.borrow().last_region.as_ref(), &layout);
            let Some(area) = area else {
                notice(
                    hwnd,
                    state,
                    "shortcut-action-capture-last",
                    "capture-last-unavailable",
                );
                return Ok(Action::SelectRegion);
            };
            area
        }
        WINDOW => {
            let source = GetForegroundWindow();
            let Some((area, target)) = foreground(source) else {
                notice(
                    hwnd,
                    state,
                    "shortcut-action-capture-window",
                    "capture-window-unavailable",
                );
                return Ok(Action::Done(None));
            };
            let clean = state.interaction_extras.get().window_capture.mode
                == otter_core::wave2_prefs::WindowCaptureMode::Clean;
            return with_fallback(
                clean,
                |isolated| {
                    let mut selected = SelectedCapture::plain(area, intent);
                    selected.window_target = isolated.then_some(target);
                    dynamic::prepare(hwnd, state, selected)
                },
                || {
                    IsWindow(Some(hwnd)).as_bool()
                        && !state.exit_requested.get()
                        && GetForegroundWindow() == source
                        && foreground(source) == Some((area, target))
                },
            )
            .map(Action::Done);
        }
        _ => return Err(Error::from(E_INVALIDARG)),
    };
    dynamic::prepare(hwnd, state, SelectedCapture::plain(screen, intent)).map(Action::Done)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::*;
    #[test]
    fn capture_instant_monitor_bounds_and_last_require_exact_topology() {
        let screens = unsafe { capture_monitors::snapshot().unwrap() };
        for &[left, top, right, bottom] in &screens {
            assert_eq!(
                unsafe { display(POINT { x: left, y: top }).unwrap() },
                RECT {
                    left,
                    top,
                    right,
                    bottom
                }
            );
        }
        let layout = [[-800, 0, 0, 600], [0, 0, 800, 600]];
        let last = Last::new([12, 23, 200, 340], layout.to_vec()).unwrap();
        assert_eq!(restore(Some(&last), last.topology()).unwrap().left, 12);
        assert_eq!(restore(Some(&last), &layout[1..]), None);
        assert_eq!(restore(None, &layout), None);
        assert_eq!(normalize(LAST), NEW_PIN);
    }
    #[test]
    fn capture_instant_window_exclusion_and_single_safe_fallback() {
        unsafe {
            assert!(foreground(GetDesktopWindow()).is_none());
            assert!(capture_window_clean::resolve_candidate(
                &[(RECT::default(), 1, std::process::id())],
                RECT::default(),
                RECT::default()
            )
            .is_none());
        }
        let mut attempts = Vec::new();
        let result = with_fallback(
            true,
            |clean| {
                attempts.push(clean);
                if clean {
                    Err(Error::from(E_FAIL))
                } else {
                    Ok(Some(42))
                }
            },
            || true,
        )
        .unwrap();
        assert_eq!((attempts, result), (vec![true, false], Some(42)));
        assert_eq!(
            with_fallback::<u8>(true, |_| Ok(None), || panic!()).unwrap(),
            None
        );
        assert!(with_fallback::<u8>(
            true,
            |clean| {
                assert!(clean);
                Err(Error::from(E_FAIL))
            },
            || false
        )
        .is_err());
    }
}
