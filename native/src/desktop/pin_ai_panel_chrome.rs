//! Host-owned strips: use the Ctrl+E Graphite roles, atomic frame and tooltip APIs.
//! The toolkit's private strip shell cannot host a variable-height queue or EDIT.
use super::{d2d_color, dip_px, skin, to_d2d, with_d2d};
use crate::desktop::strip_theme;
use neuro_mini_ui::theme::{Face, Graphite};
use std::cell::{Cell, RefCell};
use windows::core::{w, Error, Result, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_FAIL, HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::{
    CreateRoundRectRgn, DeleteObject, RestoreDC, SaveDC, SetBkMode, SetWindowRgn, HDC, TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ACTIVATE, TTM_ADDTOOLW, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP,
    TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SendMessageW, WINDOW_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

const RADIUS: i32 = 9;

pub(in super::super) unsafe fn clip(hwnd: HWND, w: i32, h: i32, dpi: u32) -> Result<()> {
    let span = dip_px(RADIUS, dpi) * 2;
    let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, span, span);
    if region.is_invalid() {
        return Err(Error::from_win32());
    }
    if SetWindowRgn(hwnd, Some(region), false) == 0 {
        let err = Error::from_win32();
        let _ = DeleteObject(region.into());
        return Err(err);
    }
    Ok(()) // On success the system owns the region.
}

pub(in super::super) unsafe fn frame(
    dc: HDC,
    client: RECT,
    dpi: u32,
    draw: impl FnOnce(&ID2D1RenderTarget, &ID2D1SolidColorBrush),
    text: impl FnOnce(HDC),
) -> Result<()> {
    neuro_mini_ui::paint_batch::control(dc, client, |mem| {
        let mut rendered = Err(Error::from(E_FAIL));
        with_d2d(|rt| {
            rendered = (|| -> Result<()> {
                let brush = rt.CreateSolidColorBrush(&d2d_color(skin::edge(), 1.0), None)?;
                rt.BindDC(mem, &client)?;
                rt.BeginDraw();
                // A GDI fill before BindDC is not a D2D clear. Initialize all
                // edge pixels before the HWND region clips the outside corners.
                rt.Clear(Some(&d2d_color(skin::panel(), 1.0)));
                let s = dpi.max(96) as f32 / 96.0;
                rt.DrawRoundedRectangle(
                    &rounded(client, 0.5 * s, RADIUS as f32 * s),
                    &brush,
                    s,
                    None,
                );
                draw(rt, &brush);
                rt.EndDraw(None, None)
            })();
        });
        rendered?;
        let saved = SaveDC(mem);
        if saved == 0 {
            return Err(Error::from_win32());
        }
        SetBkMode(mem, TRANSPARENT);
        text(mem);
        RestoreDC(mem, saved).ok()
    })
}

fn rounded(r: RECT, inset: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    let mut rect = to_d2d(r);
    rect.left += inset;
    rect.top += inset;
    rect.right -= inset;
    rect.bottom -= inset;
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}

// The 2 DIP interior inset is only paint padding, not a dead click zone.
pub(in super::super) unsafe fn button(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    slot: RECT,
    face: Face,
    enabled: bool,
    hot: bool,
    pressed: bool,
) -> u32 {
    let style = skin::face(face, enabled, hot, pressed, false);
    let s = (slot.right - slot.left) as f32 / 28.0;
    let active = matches!(face, Face::Segment { selected: true });
    if active || matches!(face, Face::Primary) || (enabled && (hot || pressed)) {
        brush.SetColor(&d2d_color(style.fill, 1.0));
        rt.FillRoundedRectangle(&rounded(slot, 2.0 * s, 5.0 * s), brush);
    }
    if active {
        brush.SetColor(&d2d_color(style.ink, 1.0));
        rt.DrawRoundedRectangle(&rounded(slot, 2.5 * s, 4.5 * s), brush, s, None);
    }
    if enabled && matches!(face, Face::Primary) {
        0x10150e
    } else {
        style.ink
    }
}

/// Owned popup: Windows destroys it with `owner`, before the route and its text.
#[derive(Default)]
pub(in super::super) struct Tooltip {
    window: Cell<HWND>,
    owner: Cell<HWND>,
    text: RefCell<HSTRING>,
}

impl Tooltip {
    pub(in super::super) unsafe fn attach(&self, owner: HWND, instance: HINSTANCE) -> Result<()> {
        let tip = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            TOOLTIPS_CLASSW,
            w!(""),
            WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        self.owner.set(owner);
        self.window.set(tip);
        let mut info = self.info(w!("").as_ptr());
        info.uFlags = TTF_SUBCLASS;
        info.rect = RECT {
            right: i32::MAX,
            bottom: i32::MAX,
            ..Default::default()
        };
        if SendMessageW(
            tip,
            TTM_ADDTOOLW,
            None,
            Some(LPARAM(&mut info as *mut _ as isize)),
        )
        .0 == 0
        {
            return Err(Error::from(E_FAIL));
        }
        self.style(strip_theme::current())
    }

    fn info(&self, text: *const u16) -> TTTOOLINFOW {
        TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            hwnd: self.owner.get(),
            uId: 1,
            lpszText: PWSTR(text.cast_mut()),
            ..Default::default()
        }
    }

    pub(in super::super) unsafe fn style(&self, theme: Graphite) -> Result<()> {
        if self.window.get().is_invalid() {
            return Ok(());
        }
        theme.style_tooltip(self.window.get())
    }

    pub(in super::super) unsafe fn show(&self, label: Option<&str>) {
        let tip = self.window.get();
        if tip.is_invalid() {
            return;
        }
        let wide = HSTRING::from(label.unwrap_or_default());
        let mut info = self.info(wide.as_ptr());
        SendMessageW(
            tip,
            TTM_UPDATETIPTEXTW,
            None,
            Some(LPARAM(&mut info as *mut _ as isize)),
        );
        self.text.replace(wide);
        SendMessageW(
            tip,
            TTM_ACTIVATE,
            Some(WPARAM(usize::from(label.is_some()))),
            None,
        );
    }
}
