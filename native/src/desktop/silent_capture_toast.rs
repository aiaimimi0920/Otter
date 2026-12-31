//! Zero-focus corner toast (`Otter.Native.SilentToast`): `WS_EX_NOACTIVATE` + `MA_NOACTIVATE` + `WDA_EXCLUDEFROMCAPTURE`, hover-pause, fade-out pixel lease release, and `[Pin image]` fallback.
use super::{image::Image, State};
use std::{
    cell::RefCell,
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::PtInRect;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, IsWindow, ShowWindow, SW_SHOWNOACTIVATE, WM_APP,
};

#[path = "silent_capture_toast_paint.rs"]
mod paint;
#[path = "silent_capture_toast_surface.rs"]
mod surface;
#[path = "silent_capture_toast_window.rs"]
mod window;
pub(super) use paint::text_layout;
use surface::paint_current;
pub(super) use window::{cursor, dispatch, report_capture_failure};

pub(super) const PIN_REQUEST: u32 = WM_APP + 0x671;
const FADE_MS: u64 = 280;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Tone {
    #[default]
    Loading,
    Success,
    Warning,
}

#[derive(Clone, Default)]
pub(super) enum Action {
    #[default]
    None,
    ToPin,
    Locate(PathBuf),
    LocateExport(PathBuf),
    LoomSettings,
}

#[derive(Default)]
pub(super) struct Controller {
    pub(super) hwnd: HWND,
    pub(super) owner: HWND,
    pub(super) anchor: POINT,
    pub(super) tone: Tone,
    pub(super) accent: Option<u32>,
    pub(super) title: String,
    pub(super) subtitle: String,
    pub(super) action: Action,
    pub(super) action_rect: RECT,
    pub(super) hover_button: bool,
    pub(super) hold: Option<(Duration, Instant)>,
    pub(super) fade_start: Option<Instant>,
    pub(super) started_at: Option<Instant>,
    pub(super) alpha: u8,
    hover_start: Option<Instant>,
    pub(super) staged: Option<(Image, POINT)>,
    cached: Option<surface::Surface>,
}

impl Controller {
    pub(super) fn hits_action(&self, pt: POINT) -> bool {
        !matches!(self.action, Action::None) && unsafe { PtInRect(&self.action_rect, pt) }.as_bool()
    }
    pub(super) fn hover(&mut self, over: bool) -> bool {
        if self.hover_button == over {
            return false;
        }
        self.hover_button = over;
        self.cached = None;
        true
    }
    fn phase(&self) -> f32 {
        let t = self
            .started_at
            .map_or(0.0, |s| s.elapsed().as_secs_f32() * 1.4);
        (t % 2.0 - 1.0).abs()
    }
    pub(super) fn step_timer(&mut self, hovered: bool) -> (bool, bool) {
        let now = Instant::now();
        let mut paint =
            self.tone == Tone::Loading || self.cached.as_ref().is_some_and(|s| !s.matches_theme());
        if hovered {
            self.hover_start.get_or_insert(now);
            if self.alpha != 255 || self.fade_start.is_some() {
                (self.alpha, self.fade_start, paint) = (255, None, true);
            }
            return (paint, false);
        }
        if let (Some(since), Some((_, until))) = (self.hover_start.take(), &mut self.hold) {
            *until = now + until.saturating_duration_since(since);
        }
        if self.hold.is_some_and(|(_, u)| now >= u) {
            let ms = now
                .duration_since(*self.fade_start.get_or_insert(now))
                .as_millis() as u64;
            if ms >= FADE_MS {
                self.alpha = 0;
                return (false, true);
            }
            self.alpha = (255 * (FADE_MS - ms) / FADE_MS).max(1) as u8;
            return (true, false);
        }
        (paint, false)
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) unsafe fn test_palette(hwnd: HWND, name: &str) -> RECT {
    window::on_timer_with_hover(hwnd, true);
    TOAST.with_borrow(|c| {
        assert_eq!(c.hwnd, hwnd);
        c.cached.as_ref().unwrap().check_panel(name);
        c.action_rect
    })
}

thread_local! {
    pub(super) static TOAST: RefCell<Controller> = RefCell::new(Controller::default());
}

pub(super) fn stage_image(owner: HWND, image: Image, origin: POINT) {
    TOAST.with_borrow_mut(|c| {
        c.owner = owner;
        c.anchor = POINT {
            x: origin.x.saturating_add(image.width as i32 / 2),
            y: origin.y.saturating_add(image.height as i32 / 2),
        };
        c.staged = Some((image, origin));
    });
}

#[inline]
pub(super) unsafe fn show(
    owner: HWND,
    anchor: Option<POINT>,
    tone: Tone,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    action: Action,
    hold_ms: Option<u64>,
) -> Result<()> {
    show_owned(
        owner,
        anchor,
        tone,
        None,
        title.into(),
        subtitle.into(),
        action,
        hold_ms,
    )
}

#[inline]
pub(super) unsafe fn show_accented(
    owner: HWND,
    anchor: Option<POINT>,
    tone: Tone,
    accent: Option<u32>,
    title: impl Into<String>,
    subtitle: impl Into<String>,
    action: Action,
    hold_ms: Option<u64>,
) -> Result<()> {
    show_owned(
        owner,
        anchor,
        tone,
        accent,
        title.into(),
        subtitle.into(),
        action,
        hold_ms,
    )
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
unsafe fn show_owned(
    owner: HWND,
    anchor: Option<POINT>,
    tone: Tone,
    accent: Option<u32>,
    title: String,
    subtitle: String,
    action: Action,
    hold_ms: Option<u64>,
) -> Result<()> {
    let hwnd = match window::ensure_window() {
        Ok(hwnd) => hwnd,
        Err(error) => {
            hide_and_clear(true);
            return Err(error);
        }
    };
    let now = Instant::now();
    TOAST.with_borrow_mut(|c| {
        c.owner = owner;
        c.anchor = anchor.unwrap_or(c.anchor);
        if anchor.is_some() {
            c.staged = None;
        }
        c.cached = None;
        (c.tone, c.accent, c.hover_button, c.alpha) = (tone, accent, false, 255);
        (c.title, c.subtitle, c.action) = (title, subtitle, action);
        c.hold = hold_ms.map(|ms| (Duration::from_millis(ms), now + Duration::from_millis(ms)));
        (c.fade_start, c.hover_start, c.started_at) = (None, None, Some(now));
    });
    if let Err(error) = paint_current(hwnd).and_then(|()| window::start_timer(hwnd)) {
        hide_and_clear(true);
        return Err(error);
    }
    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    Ok(())
}

pub(super) unsafe fn hide_and_clear(clear_staged: bool) -> (HWND, Action) {
    let (hwnd, action) = TOAST.with_borrow_mut(|c| {
        (c.hold, c.fade_start, c.hover_button) = (None, None, false);
        c.cached = None;
        if clear_staged {
            c.staged = None;
        }
        (c.hwnd, std::mem::replace(&mut c.action, Action::None))
    });
    window::hide_window(hwnd);
    (hwnd, action)
}

pub(super) unsafe fn pin_staged(hwnd: HWND, state: &State) -> bool {
    let Some((image, origin)) =
        TOAST.with_borrow_mut(|c| (c.owner == hwnd).then(|| c.staged.take()).flatten())
    else {
        return false;
    };
    if !super::tool_panel_availability::Availability::capture(state)
        .is_some_and(|value| value.allows(super::capture_input::SILENT_OCR))
    {
        return false;
    }
    // The fallback may contain a private Boolean hole; never persist its bounding rectangle for R.
    super::open_job::start_ordinary_sdr(hwnd, state, image, origin, None)
        .map_err(|e| eprintln!("native-silent-toast-pin: {e}"))
        .is_ok()
}

pub(super) unsafe fn shutdown() {
    let (hwnd, _) = hide_and_clear(true);
    if !hwnd.is_invalid() && IsWindow(Some(hwnd)).as_bool() {
        let _ = DestroyWindow(hwnd);
    }
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-capture",
        feature = "test-loom"
    )
))]
pub(super) fn test_snapshot() -> (HWND, Tone, bool) {
    TOAST.with_borrow(|c| (c.hwnd, c.tone, c.staged.is_some()))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
pub(super) fn test_title() -> String {
    TOAST.with_borrow(|c| c.title.clone())
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
pub(super) unsafe fn test_expire_now() {
    let hwnd = TOAST.with_borrow_mut(|c| {
        let past = Instant::now() - Duration::from_secs(10);
        (c.hold, c.fade_start) = (Some((Duration::from_secs(1), past)), Some(past));
        c.hwnd
    });
    if !hwnd.is_invalid() {
        window::on_timer_with_hover(hwnd, false);
    }
}
