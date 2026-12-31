//! System trackbar and bounded position mapping; the dialog destroys child windows, with no threads or timers.
use crate::desktop::modal_shell;
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, TBM_SETPOS, TBM_SETRANGEMAX,
    TBM_SETRANGEMIN, TBS_AUTOTICKS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetClientRect, IsWindow, SendMessageW, HMENU, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_PAINT, WM_PRINTCLIENT, WM_SETFOCUS, WM_USER, WS_CHILD, WS_TABSTOP, WS_VISIBLE,
};
const TICKS: i32 = 10000;
// Windows SDK defines TBM_GETPOS = WM_USER; windows 0.60 does not generate this alias.
const TBM_GETPOS: u32 = WM_USER;
pub(super) const ID: i32 = 105;
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Range {
    min: f64,
    max: f64,
    step: f64,
    current: f64,
}
impl Range {
    pub(in crate::desktop) fn ratio(self) -> f32 {
        (self.position() as f32 / TICKS as f32).clamp(0.0, 1.0)
    }
    pub(in crate::desktop) fn scrubbed(self, start_ratio: f32, delta_ratio: f32) -> Option<f64> {
        let target = ((start_ratio + delta_ratio).clamp(0.0, 1.0) * TICKS as f32).round() as i32;
        self.value(target)
    }
    pub fn new(current: f64, min: Option<f64>, max: Option<f64>, step: f64) -> Option<Self> {
        if !current.is_finite() || !step.is_finite() || step <= 0.0 {
            return None;
        }
        let min = min.unwrap_or(current.min(0.0));
        let max = max.unwrap_or((min + step).max(current).max(100.0)).max(min);
        if !min.is_finite() || !max.is_finite() || !(max - min).is_finite() {
            return None;
        }
        Some(Self {
            min,
            max,
            step,
            current,
        })
    }
    fn position(self) -> i32 {
        if self.max <= self.min {
            return 0;
        }
        (((self.current - self.min) / (self.max - self.min)).clamp(0.0, 1.0) * TICKS as f64).round()
            as i32
    }
    fn value(self, position: i32) -> Option<f64> {
        let span = self.max - self.min;
        let tick = f64::from(position.clamp(0, TICKS));
        let product = span * tick;
        // Preserve ordinary rounding, but scale the tick first if its product overflows.
        let offset = if product.is_finite() {
            product / f64::from(TICKS)
        } else {
            span * (tick / f64::from(TICKS))
        };
        let raw = (self.min + offset).min(self.max);
        let steps = (raw - self.min) / self.step;
        let stepped = if steps.is_finite() {
            // A rounded step beyond the finite span saturates before translating by min.
            (self.min + (steps.round() * self.step).min(span)).min(self.max)
        } else {
            // Such a small step cannot affect the representable offset.
            raw
        };
        super::parameter_number::normalize(stepped, Some(self.min), Some(self.max))
    }
}
pub(super) struct Control {
    hwnd: HWND,
    range: Range,
}
impl Control {
    pub(super) fn handle(&self) -> HWND {
        self.hwnd
    }
    pub unsafe fn create(parent: HWND, rect: RECT, range: Range) -> Result<Self> {
        Self::mount(parent, rect, range, false)
    }
    pub(super) unsafe fn create_panel(parent: HWND, rect: RECT, range: Range) -> Result<Self> {
        Self::mount(parent, rect, range, true)
    }
    unsafe fn mount(parent: HWND, rect: RECT, range: Range, panel: bool) -> Result<Self> {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        })
        .ok()?;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("msctls_trackbar32"),
            None,
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(TBS_AUTOTICKS),
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            Some(parent),
            Some(HMENU(ID as usize as *mut _)),
            None,
            None,
        )?;
        SendMessageW(hwnd, TBM_SETRANGEMIN, Some(WPARAM(0)), Some(LPARAM(0)));
        SendMessageW(
            hwnd,
            TBM_SETRANGEMAX,
            Some(WPARAM(1)),
            Some(LPARAM(TICKS as isize)),
        );
        let _ = SetWindowSubclass(hwnd, Some(skin_proc), 1, usize::from(panel));
        let mut control = Self { hwnd, range };
        control.sync(range);
        Ok(control)
    }
    pub unsafe fn sync(&mut self, range: Range) {
        self.range = range;
        SendMessageW(
            self.hwnd,
            TBM_SETPOS,
            Some(WPARAM(1)),
            Some(LPARAM(range.position() as isize)),
        );
        let _ = InvalidateRect(Some(self.hwnd), None, false);
    }
    pub unsafe fn changed(&self, child: LPARAM) -> Option<String> {
        if child.0 != self.hwnd.0 as isize {
            return None;
        }
        let position = SendMessageW(self.hwnd, TBM_GETPOS, None, None).0 as i32;
        Some(self.range.value(position)?.to_string())
    }
}

unsafe fn paint_trackbar(hwnd: HWND, dc: HDC, _panel: bool) {
    let mut rc = RECT::default();
    if dc.is_invalid() || GetClientRect(hwnd, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    let pos = (SendMessageW(hwnd, TBM_GETPOS, None, None).0 as i32).clamp(0, TICKS);
    let enabled = IsWindowEnabled(hwnd).as_bool();
    let focused = GetFocus() == hwnd && enabled;
    let pad = modal_shell::px(hwnd, 7).min(rc.right / 3);
    let th = modal_shell::px(hwnd, 4).max(3);
    let kr = modal_shell::px(hwnd, 6).max(4);
    let cy = rc.bottom / 2;
    let [x0, x1] = [pad, (rc.right - pad).max(pad + 1)];
    let kx = x0 + (((x1 - x0) as i64 * pos as i64 + (TICKS / 2) as i64) / TICKS as i64) as i32;
    if _panel && x0 > 0 && x1 < rc.right {
        use neuro_mini_ui::theme::{Interaction, SliderState};
        let state = SliderState {
            start: x0,
            end: x1,
            thumb: kx,
            interaction: if enabled {
                Interaction::Idle
            } else {
                Interaction::Disabled
            },
            keyboard_focus: focused,
            accent_thumb: false,
        };
        match super::document_window::parameter_panel::theme::form(hwnd)
            .and_then(|form| form.paint_slider(dc, rc, state))
        {
            Ok(()) => return,
            Err(error) => eprintln!("native-parameter-slider: {error}"),
        }
    }
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        modal_shell::aa::fill(mem, rc, modal_shell::BG_CARD);
        let track = RECT {
            left: x0,
            top: cy - th / 2,
            right: x1,
            bottom: cy + (th + 1) / 2,
        };
        modal_shell::aa::rounded(mem, track, th / 2, 0x262E3B, 0x262E3B);
        if kx > x0 {
            let active = if enabled {
                modal_shell::accent()
            } else {
                0x4A5568
            };
            let fill = RECT { right: kx, ..track };
            modal_shell::aa::rounded(mem, fill, th / 2, active, active);
        }
        let knob = RECT {
            left: kx - kr,
            top: cy - kr,
            right: kx + kr,
            bottom: cy + kr,
        };
        let body = if enabled {
            modal_shell::text_main()
        } else {
            modal_shell::BG_CARD
        };
        let ring = if focused { modal_shell::accent() } else { body };
        modal_shell::aa::rounded(mem, knob, kr, body, ring);
        Ok(())
    });
}

unsafe extern "system" fn skin_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    panel: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            paint_trackbar(hwnd, dc, panel != 0);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            paint_trackbar(hwnd, HDC(wp.0 as _), panel != 0);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(skin_proc), id);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => {
            let out = DefSubclassProc(hwnd, msg, wp, lp);
            if matches!(
                msg,
                WM_MOUSEMOVE
                    | WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | WM_KEYDOWN
                    | WM_SETFOCUS
                    | WM_KILLFOCUS
            ) && IsWindow(Some(hwnd)).as_bool()
            {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            out
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn range_quantizes_from_minimum_and_handles_missing_bounds() {
        let range = Range::new(0.3, Some(0.1), Some(1.1), 0.2).unwrap();
        assert_eq!(range.position(), 2000);
        assert_eq!(range.value(5000), Some(0.7));
        assert_eq!(range.value(-1), Some(0.1));
        assert_eq!(range.value(20000), Some(1.1));
        let fallback = Range::new(2.0, None, None, 1.0).unwrap();
        assert_eq!(fallback.value(TICKS), Some(100.0));
        assert_eq!(
            Range::new(2.0, Some(4.0), Some(1.0), 1.0)
                .unwrap()
                .value(TICKS),
            Some(4.0)
        );
        assert!(Range::new(0.0, Some(-f64::MAX), Some(f64::MAX), 1.0).is_none());
    }
    #[test]
    fn finite_range_survives_interpolation_and_step_overflow() {
        let wide = Range::new(0.0, Some(0.0), Some(1.6e308), 4e307).unwrap();
        assert_eq!(wide.value(TICKS / 2), Some(8e307));
        assert_eq!(wide.value(TICKS), Some(1.6e308));
        let tiny = Range::new(0.0, Some(0.0), Some(1.0), f64::from_bits(1)).unwrap();
        assert_eq!(tiny.value(TICKS / 2), Some(0.5));
        let overshoot = Range::new(-f64::MAX, Some(-f64::MAX), Some(0.0), 1e308).unwrap();
        assert_eq!(overshoot.value(TICKS), Some(0.0));
    }
    #[test]
    fn hidden_native_control_roundtrips_position_and_rejects_other_sender() {
        unsafe {
            let parent = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                None,
                WINDOW_STYLE::default(),
                0,
                0,
                300,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let range = Range::new(0.0, Some(0.0), Some(1.0), 0.1).unwrap();
            let control = Control::create(
                parent,
                RECT {
                    left: 0,
                    top: 0,
                    right: 250,
                    bottom: 30,
                },
                range,
            )
            .unwrap();
            SendMessageW(
                control.hwnd,
                TBM_SETPOS,
                Some(WPARAM(0)),
                Some(LPARAM(3000)),
            );
            assert_eq!(
                control.changed(LPARAM(control.hwnd.0 as isize)).as_deref(),
                Some("0.3")
            );
            assert!(control.changed(LPARAM(parent.0 as isize)).is_none());
            DestroyWindow(parent).unwrap();
            assert!(!IsWindow(Some(control.hwnd)).as_bool());
        }
    }
}
