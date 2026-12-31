//! Same-spot bidirectional ear handle (`Otter.Native.QuickAccessEar`) and dark hover tooltip (`Otter.Native.QuickAccessTip`).
//! Owns the single shared 33ms stack timer for all Quick Access cards.
use super::layered_popup_surface::{make_rt, submit};
use super::{
    quick_access_icons as icons,
    quick_access_paint::{color, rc_f},
};
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use otter_core::quick_access_model::{scale_dip, Expansion, WorkArea};
use std::sync::Once;
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::GdiFlush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};

const EAR_CLASS: PCWSTR = w!("Otter.Native.QuickAccessEar");
const TIP_CLASS: PCWSTR = w!("Otter.Native.QuickAccessTip");
const NON_RUDE: PCWSTR = w!("NonRudeHWND");
pub(super) const TIMER_ID: usize = 0x4F78;
static REGISTER: Once = Once::new();

unsafe fn register_classes() {
    REGISTER.call_once(|| {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let ear = WNDCLASSW {
            lpfnWndProc: Some(ear_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            lpszClassName: EAR_CLASS,
            ..Default::default()
        };
        let tip = WNDCLASSW {
            lpfnWndProc: Some(tip_proc),
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: TIP_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&ear);
        let _ = RegisterClassW(&tip);
    });
}

unsafe fn create_excluded(class: PCWSTR, extra: WINDOW_EX_STYLE) -> Result<HWND> {
    register_classes();
    let inst = GetModuleHandleW(None)?;
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | extra,
        class,
        w!(""),
        WS_POPUP,
        0,
        0,
        1,
        1,
        None,
        None,
        Some(inst.into()),
        None,
    )?;
    let mut affinity = 0u32;
    let ok = SetPropW(hwnd, NON_RUDE, Some(HANDLE(1usize as *mut _)))
        .and_then(|()| SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE))
        .and_then(|()| GetWindowDisplayAffinity(hwnd, &mut affinity));
    if ok.is_err() || affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        let _ = DestroyWindow(hwnd);
        return Err(Error::new(
            E_FAIL,
            "Quick Access ear capture exclusion unavailable",
        ));
    }
    Ok(hwnd)
}

#[derive(Default)]
pub(super) struct EarWindow {
    pub hwnd: HWND,
    timer_running: bool,
}

impl EarWindow {
    pub(super) unsafe fn ensure(&mut self) -> Result<HWND> {
        if !self.hwnd.is_invalid() && IsWindow(Some(self.hwnd)).as_bool() {
            return Ok(self.hwnd);
        }
        let hwnd = create_excluded(EAR_CLASS, WINDOW_EX_STYLE(0))?;
        self.hwnd = hwnd;
        Ok(hwnd)
    }

    pub(super) unsafe fn set_timer(&mut self, enable: bool) {
        if self.hwnd.is_invalid() || !IsWindow(Some(self.hwnd)).as_bool() {
            self.timer_running = false;
            return;
        }
        if enable && !self.timer_running {
            self.timer_running = SetTimer(Some(self.hwnd), TIMER_ID, 33, None) != 0;
        } else if !enable && self.timer_running {
            let _ = KillTimer(Some(self.hwnd), TIMER_ID);
            self.timer_running = false;
        }
    }

    pub(super) unsafe fn present(
        &mut self,
        rect: WorkArea,
        dpi: u32,
        expansion: Expansion,
        count: usize,
        hovered: bool,
        corner: otter_core::wave3_prefs::DockCorner,
    ) -> Result<()> {
        let hwnd = self.ensure()?;
        let size = SIZE {
            cx: rect.width().max(1),
            cy: rect.height().max(1),
        };
        let s = dpi.clamp(96, 768) as f32 / 96.0;
        let (bitmap, factory, dw, rt) = make_rt(size)?;
        let rad = 6.0 * s;
        let left_edge = corner.left();
        let horizontal = corner == otter_core::wave3_prefs::DockCorner::TopCenter;
        // Round only the inward edge. Mirror the vectors but not the count glyphs.
        let body = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: if left_edge { -rad - 1. } else { 0.5 },
                top: if horizontal { -rad - 1. } else { 0.5 },
                right: size.cx as f32
                    + if left_edge || horizontal {
                        -0.5
                    } else {
                        rad + 1.0
                    },
                bottom: size.cy as f32 - 0.5,
            },
            radiusX: rad,
            radiusY: rad,
        };
        let c = super::strip_theme::current().colors();
        let bg = rt.CreateSolidColorBrush(&color(c.panel, 0.96), None)?;
        let br =
            rt.CreateSolidColorBrush(&color(if hovered { c.accent } else { c.scroll }, 1.0), None)?;
        let accent = rt.CreateSolidColorBrush(&color(c.accent, 1.0), None)?;
        let fg =
            rt.CreateSolidColorBrush(&color(if hovered { c.accent } else { c.text }, 1.0), None)?;
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F::default()));
        rt.FillRoundedRectangle(&body, &bg);
        rt.DrawRoundedRectangle(&body, &br, 1.0, None);
        if horizontal {
            top::draw(&rt, &factory, &dw, &accent, size, s, expansion, count);
        } else if expansion == Expansion::Locked {
            icons::draw_lock(
                &rt,
                &factory,
                size.cx as f32 * 0.5,
                size.cy as f32 * 0.5,
                1.25 * s,
                true,
                &accent,
            );
        } else if expansion == Expansion::Folded {
            let accent_x = if left_edge {
                size.cx as f32 - 1.5 - 2. * s
            } else {
                1.5
            };
            rt.FillRectangle(
                &D2D_RECT_F {
                    left: accent_x,
                    top: 6.0 * s,
                    right: accent_x + 2.0 * s,
                    bottom: size.cy as f32 - 6.0 * s,
                },
                &accent,
            );
            icons::draw_chevron(
                &rt,
                &factory,
                size.cx as f32 * if left_edge { 0.42 } else { 0.58 },
                size.cy as f32 * 0.34,
                s * 0.8,
                !left_edge,
                &fg,
            );
            if let Ok(fmt) = dw.CreateTextFormat(
                w!("Consolas"),
                None,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                8.5 * s,
                w!(""),
            ) {
                let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let label: Vec<u16> = count.to_string().encode_utf16().collect();
                rt.DrawText(
                    &label,
                    &fmt,
                    &D2D_RECT_F {
                        left: 1.0,
                        top: size.cy as f32 * 0.52,
                        right: size.cx as f32,
                        bottom: size.cy as f32 - 2.0 * s,
                    },
                    &accent,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        } else {
            icons::draw_chevron(
                &rt,
                &factory,
                size.cx as f32 * 0.5,
                size.cy as f32 * 0.5,
                s * 0.95,
                left_edge,
                &fg,
            );
        }
        rt.EndDraw(None, None).map_err(Error::from)?;
        GdiFlush().ok()?;
        submit(
            hwnd,
            POINT {
                x: rect.left,
                y: rect.top,
            },
            size,
            &bitmap,
        )?;
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }

    pub(super) unsafe fn hide(&mut self) {
        self.set_timer(false);
        if !self.hwnd.is_invalid() && IsWindow(Some(self.hwnd)).as_bool() {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub(super) unsafe fn destroy(&mut self) {
        self.set_timer(false);
        if !self.hwnd.is_invalid() && IsWindow(Some(self.hwnd)).as_bool() {
            let _ = DestroyWindow(self.hwnd);
        }
        self.hwnd = HWND::default();
    }
}

#[derive(Default)]
pub(super) struct TipWindow {
    hwnd: HWND,
    shown: Option<(
        &'static str,
        RECT,
        WorkArea,
        u32,
        neuro_mini_ui::theme::Graphite,
    )>,
}

impl TipWindow {
    pub(super) unsafe fn show(
        &mut self,
        key: &'static str,
        anchor: RECT,
        work: WorkArea,
        dpi: u32,
    ) {
        if self.hwnd.is_invalid() || !IsWindow(Some(self.hwnd)).as_bool() {
            let Ok(h) = create_excluded(TIP_CLASS, WS_EX_TRANSPARENT) else {
                return;
            };
            self.hwnd = h;
            self.shown = None;
        }
        let target = (key, anchor, work, dpi, super::strip_theme::current());
        if self.shown == Some(target) {
            self.raise();
            return;
        }
        self.hide();
        let text = crate::ui_text::text(key);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let s = dpi.clamp(96, 768) as f32 / 96.0;
        let est_w = (text
            .chars()
            .map(|c| if c.is_ascii() { 6.6 } else { 12.2 })
            .sum::<f32>()
            * s
            + 16.0 * s)
            .ceil() as i32;
        let size = SIZE {
            cx: est_w.max(scale_dip(36, dpi)),
            cy: scale_dip(24, dpi),
        };
        let Ok((bitmap, _, dw, rt)) = make_rt(size) else {
            return;
        };
        let Ok(fmt) = dw.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            11.0 * s,
            w!(""),
        ) else {
            return;
        };
        let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let rc = RECT {
            left: 0,
            top: 0,
            right: size.cx,
            bottom: size.cy,
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: size.cx as f32 - 0.5,
                bottom: size.cy as f32 - 0.5,
            },
            radiusX: 4.0 * s,
            radiusY: 4.0 * s,
        };
        let c = super::strip_theme::current().colors();
        let (Ok(bg), Ok(br), Ok(fg)) = (
            rt.CreateSolidColorBrush(&color(c.panel, 0.96), None),
            rt.CreateSolidColorBrush(&color(c.edge, 1.0), None),
            rt.CreateSolidColorBrush(&color(c.text, 1.0), None),
        ) else {
            return;
        };
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F::default()));
        rt.FillRoundedRectangle(&rr, &bg);
        rt.DrawRoundedRectangle(&rr, &br, 1.0, None);
        rt.DrawText(
            &wide,
            &fmt,
            &rc_f(rc),
            &fg,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        if rt.EndDraw(None, None).is_err() || !GdiFlush().as_bool() {
            return;
        }
        let x = (anchor.left + (anchor.right - anchor.left - size.cx) / 2)
            .clamp(work.left + 4, (work.right - size.cx - 4).max(work.left + 4));
        let y = if anchor.top - size.cy - scale_dip(6, dpi) >= work.top {
            anchor.top - size.cy - scale_dip(6, dpi)
        } else {
            anchor.bottom + scale_dip(6, dpi)
        };
        if submit(self.hwnd, POINT { x, y }, size, &bitmap).is_ok() {
            self.shown = Some(target);
            self.raise();
        }
    }

    unsafe fn raise(&self) {
        let _ = SetWindowPos(
            self.hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
    }

    pub(super) unsafe fn hide(&mut self) {
        if self.shown.take().is_some() && IsWindow(Some(self.hwnd)).as_bool() {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub(super) unsafe fn destroy(&mut self) {
        self.shown = None;
        if !self.hwnd.is_invalid() && IsWindow(Some(self.hwnd)).as_bool() {
            let _ = DestroyWindow(self.hwnd);
        }
        self.hwnd = HWND::default();
    }
}

#[path = "quick_access_ear_top.rs"]
mod top;

unsafe extern "system" fn ear_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEMOVE => {
            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            });
            super::quick_access_dock::on_ear_hover(true);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            super::quick_access_dock::on_ear_hover(false);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            super::quick_access_dock::on_ear_click();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = (wp.0 >> 16) as i16 as i32;
            super::quick_access_dock::on_stack_wheel(delta);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_ID => {
            super::quick_access_dock::on_timer();
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = RemovePropW(hwnd, NON_RUDE);
            let _ = KillTimer(Some(hwnd), TIMER_ID);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn tip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_NCDESTROY => {
            let _ = RemovePropW(hwnd, NON_RUDE);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
