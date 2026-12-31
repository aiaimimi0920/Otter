//! Shared one-shot countdown. A missing rectangle means freeze the desktop at expiry.
#[path = "capture_delay_launch.rs"]
mod launch;
use super::{
    capture_input, tool_panel::font, tool_panel_availability::Availability, State, Window,
};
#[path = "capture_countdown_cancel.rs"]
mod close;
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant},
};
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

pub(super) const START: usize = 0x1ef1;
const BADGE_SUBCLASS: usize = 0x434442;
const BORDER_SUBCLASS: usize = 0x434446;
const SIGNAL: COLORREF = COLORREF(0x38ffd9);

struct Pending {
    host: HWND,
    timer: usize,
    deadline: Instant,
    retried: bool,
    region: Option<RECT>,
    duration: Duration,
    close: close::Button,
    hud: Window,
    _frame: Option<[Window; 4]>,
    shown: u32,
}
impl Drop for Pending {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.host), self.timer);
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn capture_delay_freeze_has_no_frame_and_retires_before_one_callback() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let owner = Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let state = State::new(None, false).unwrap();
        for abort in [true, false] {
            start_at(owner.0, &state, 3, None, POINT::default()).unwrap();
            let (id, badge, button) = ACTIVE.with_borrow_mut(|p| {
                let p = p.as_mut().unwrap();
                assert!(p._frame.is_none());
                p.deadline = Instant::now();
                (p.timer, p.hud.0, p.close.window.0)
            });
            let mut affinity = 0;
            GetWindowDisplayAffinity(badge, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
            let styles = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
            assert_eq!(
                GetWindowLongPtrW(badge, GWL_EXSTYLE) as u32 & styles.0,
                styles.0
            );
            overlay::verify_refresh(badge, None);
            if abort {
                close::verify_click();
            } else {
                let mut fired = 0;
                assert!(dispatch_with(
                    owner.0,
                    &state,
                    WM_TIMER,
                    WPARAM(id),
                    |area| {
                        assert!(area.is_none() && !active());
                        assert!(
                            !IsWindow(Some(badge)).as_bool() && !IsWindow(Some(button)).as_bool()
                        );
                        fired += 1;
                        Ok(())
                    }
                ));
                assert_eq!(fired, 1);
            }
            assert!(!dispatch_with(
                owner.0,
                &state,
                WM_TIMER,
                WPARAM(id),
                |_| panic!("duplicate")
            ));
        }
    });
}
thread_local! {
    static ACTIVE: RefCell<Option<Pending>> = const { RefCell::new(None) };
    // Never reuse timer IDs: KillTimer does not remove already queued WM_TIMER messages.
    static NEXT: Cell<usize> = const { Cell::new(0x33000000) };
}
pub(super) fn active() -> bool {
    ACTIVE.with_borrow(|p| p.is_some())
}
pub(super) fn cancel() {
    drop(ACTIVE.with_borrow_mut(Option::take));
}
pub(super) fn ready(state: &State) -> bool {
    !state.exit_requested.get()
        && !state.session_end.paused()
        && Availability::capture(state).is_some_and(|a| a.allows(capture_input::NEW_PIN))
}
fn label(seconds: u32, r: Option<RECT>) -> HSTRING {
    let Some(r) = r else {
        return HSTRING::from(crate::ui_text::format1(
            "capture-countdown-freeze",
            "seconds",
            seconds.to_string(),
        ));
    };
    HSTRING::from(crate::ui_text::format2(
        "capture-countdown-badge",
        "seconds",
        seconds.to_string(),
        "size",
        format!("{}×{}", r.right - r.left, r.bottom - r.top),
    ))
}

#[path = "capture_countdown_overlay.rs"]
mod overlay;
use overlay::build_overlay;

pub(super) unsafe fn start(hwnd: HWND, state: &State, command: usize) -> Result<()> {
    let result = try_start(hwnd, state, command);
    if let Err(error) = &result {
        capture_input::report_start_failure(hwnd, state, "tray-delay", error);
    }
    result
}

unsafe fn try_start(hwnd: HWND, state: &State, command: usize) -> Result<()> {
    if command != START {
        return Err(Error::from(E_INVALIDARG));
    }
    if active() || !ready(state) || !capture_input::exclusive_available(state) {
        return Ok(());
    }
    let Some(prefs) = launch::show(hwnd, state)? else {
        return Ok(());
    };
    if !IsWindow(Some(hwnd)).as_bool() || !ready(state) {
        return Ok(());
    }
    if state.delay_capture_prefs.replace(prefs) != prefs {
        state.wave3_prefs_update_requested.set(true);
    }
    let region = match prefs.mode {
        otter_core::wave3_prefs::DelayCaptureMode::DelayThenFreeze => None,
        otter_core::wave3_prefs::DelayCaptureMode::RegionFirst => {
            let Some(r) = capture_input::select_delay_region(hwnd, state)? else {
                return Ok(());
            };
            Some(r)
        }
    };
    start_region(hwnd, state, prefs.seconds, region)
}

unsafe fn start_region(
    hwnd: HWND,
    state: &State,
    seconds: u32,
    region: Option<RECT>,
) -> Result<()> {
    let mut corner = POINT::default();
    if let Some(r) = region {
        corner = POINT {
            x: r.left,
            y: r.top,
        };
    } else {
        GetCursorPos(&mut corner)?;
    }
    start_at(hwnd, state, seconds, region, corner)
}

unsafe fn start_at(
    hwnd: HWND,
    state: &State,
    seconds: u32,
    region: Option<RECT>,
    corner: POINT,
) -> Result<()> {
    if active() || !ready(state) || !IsWindow(Some(hwnd)).as_bool() {
        return Ok(());
    }
    let timer = NEXT
        .with(|n| {
            let v = n.get();
            n.set(v.checked_add(1)?);
            Some(v)
        })
        .ok_or_else(|| Error::new(E_OUTOFMEMORY, "Capture timer identity exhausted"))?;
    let (hud, close, frame) = build_overlay(region, seconds, corner)?;
    if !IsWindow(Some(hwnd)).as_bool() || !ready(state) || active() {
        return Ok(());
    }
    let duration = Duration::from_secs(seconds.into());
    let deadline = Instant::now() + duration;
    if SetTimer(Some(hwnd), timer, 200, None) == 0 {
        return Err(Error::from_win32());
    }
    ACTIVE.with_borrow_mut(|slot| {
        *slot = Some(Pending {
            host: hwnd,
            timer,
            deadline,
            duration,
            retried: false,
            region,
            close,
            hud,
            _frame: frame,
            shown: seconds,
        })
    });
    Ok(())
}

pub(super) unsafe fn dispatch(hwnd: HWND, state: &State, msg: u32, wp: WPARAM) -> bool {
    dispatch_with(hwnd, state, msg, wp, |region| {
        capture_input::delayed(hwnd, state, region)
    })
}
unsafe fn dispatch_with(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    capture: impl FnOnce(Option<RECT>) -> Result<()>,
) -> bool {
    if !matches!(
        msg,
        WM_DESTROY | WM_DISPLAYCHANGE | WM_QUERYENDSESSION | WM_TIMER
    ) {
        return false;
    }
    let matches = ACTIVE.with_borrow(|p| {
        p.as_ref()
            .is_some_and(|p| p.host == hwnd && (msg != WM_TIMER || p.timer == wp.0))
    });
    if !matches {
        return false;
    }
    if msg != WM_TIMER || state.exit_requested.get() || state.session_end.paused() {
        cancel();
        return msg == WM_TIMER;
    }
    enum Step {
        Tick(Option<(HWND, Option<u32>, Option<RECT>)>),
        Fire(Option<RECT>),
        Busy,
    }
    let now = Instant::now();
    let due = ACTIVE.with_borrow(|p| p.as_ref().is_some_and(|p| now >= p.deadline));
    let busy = due && (!ready(state) || !capture_input::exclusive_available(state));
    let step = ACTIVE.with_borrow_mut(|p| {
        let p = p.as_mut()?;
        let remaining = p
            .deadline
            .saturating_duration_since(now)
            .as_nanos()
            .div_ceil(1_000_000_000) as u32;
        if remaining == 0 {
            if busy {
                if p.retried {
                    return Some(Step::Busy);
                }
                // Reuse the periodic 200 ms timer and retain the cancellable HUD.
                p.retried = true;
                p.deadline = now + Duration::from_millis(200);
                return Some(Step::Tick(None));
            }
            return Some(Step::Fire(p.region));
        }
        let changed = p.shown != remaining;
        p.shown = remaining;
        Some(Step::Tick(Some((
            p.hud.0,
            changed.then_some(remaining),
            p.region,
        ))))
    });
    let result = match step {
        Some(Step::Tick(Some((badge, n, r)))) => overlay::refresh(badge, n, r),
        Some(Step::Tick(None)) | None => Ok(()),
        Some(Step::Busy) => Err(Error::new(
            E_ABORT,
            crate::ui_text::text("capture-delay-busy"),
        )),
        Some(Step::Fire(region)) => {
            cancel(); // Destroy frame and badge before compositor fence so neither appears in captured pixels.
            DwmFlush().and_then(|_| capture(region))
        }
    };
    if let Err(error) = result {
        cancel();
        capture_input::report_start_failure(hwnd, state, "tray-delay", &error);
    }
    true
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn countdown_cancel_and_stale_ticks_never_capture_and_expiry_retires_hud_first() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let owner = Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let state = State::new(None, false).unwrap();
        let target = RECT {
            left: 24,
            top: 48,
            right: 184,
            bottom: 148,
        };
        let read = || {
            ACTIVE.with_borrow(|slot| {
                slot.as_ref().map(|p| {
                    (
                        p.timer,
                        p.hud.0,
                        p._frame.as_ref().unwrap()[0].0,
                        p.region.unwrap(),
                    )
                })
            })
        };
        start_region(owner.0, &state, 3, Some(target)).unwrap();
        let (old, hud, border, saved_rect) = read().unwrap();
        assert_eq!(saved_rect, target);
        overlay::verify_refresh(hud, Some(target));
        assert!(!state.capture_active.get());
        for w in [hud, border] {
            let style = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
            assert_eq!(
                style & (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0,
                (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0
            );
            let mut affinity = 0;
            GetWindowDisplayAffinity(w, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        }
        start_region(owner.0, &state, 5, Some(target)).unwrap();
        assert_eq!(read(), Some((old, hud, border, target)));
        assert!(dispatch_with(
            owner.0,
            &state,
            WM_TIMER,
            WPARAM(old),
            |_| panic!("early capture")
        ));
        close::verify_click();
        assert!(!IsWindow(Some(hud)).as_bool() && !IsWindow(Some(border)).as_bool());
        start_region(owner.0, &state, 5, Some(target)).unwrap();
        assert!(!dispatch_with(
            owner.0,
            &state,
            WM_TIMER,
            WPARAM(old),
            |_| panic!("stale capture")
        ));
        dispatch_with(owner.0, &state, WM_DISPLAYCHANGE, WPARAM(0), |_| {
            panic!("invalidated")
        });
        assert!(!active());
        start_region(owner.0, &state, 3, Some(target)).unwrap();
        let (id, hud, border, _) = read().unwrap();
        let button = ACTIVE.with_borrow(|p| p.as_ref().unwrap().close.window.0);
        ACTIVE.with_borrow_mut(|slot| slot.as_mut().unwrap().deadline = Instant::now());
        state.file_dialog.set(true);
        let before = Instant::now();
        assert!(dispatch_with(
            owner.0,
            &state,
            WM_TIMER,
            WPARAM(id),
            |_| panic!("captured through menu")
        ));
        assert_eq!(read(), Some((id, hud, border, target)));
        ACTIVE.with_borrow_mut(|slot| {
            let pending = slot.as_mut().unwrap();
            assert!(pending.retried && pending.deadline >= before + Duration::from_millis(200));
            pending.deadline = Instant::now();
        });
        state.file_dialog.set(false);
        let called = Cell::new(None);
        assert!(dispatch_with(
            owner.0,
            &state,
            WM_TIMER,
            WPARAM(id),
            |rect| {
                assert!(
                    !active()
                        && !IsWindow(Some(button)).as_bool()
                        && !IsWindow(Some(hud)).as_bool()
                        && !IsWindow(Some(border)).as_bool()
                );
                called.set(rect);
                Ok(())
            }
        ));
        assert_eq!(called.get(), Some(target));
        start_region(owner.0, &state, 3, Some(target)).unwrap();
        let (id, _, _, _) = read().unwrap();
        state.capture_active.set(true);

        for retry in [true, false] {
            ACTIVE.with_borrow_mut(|slot| slot.as_mut().unwrap().deadline = Instant::now());
            assert!(dispatch_with(
                owner.0,
                &state,
                WM_TIMER,
                WPARAM(id),
                |_| panic!("busy capture")
            ));
            assert_eq!(active(), retry);
        }
    });
}
