//! Offscreen Direct2D + DIB shell, gradient, and slider-thumb rendering for the modern color inspector.
use super::layout::{px, Layout};
use super::Data;
use neuro_mini_ui::Rgba;
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
    },
};

#[path = "color_picker_paint_controls.rs"]
mod controls_paint;
use crate::desktop::chrome_skin as skin;
pub(super) use controls_paint::control;
// A preferences picker borrows only the sheet's colors. Do not publish its draft
// into the application: the nested pump can also paint unrelated windows.
pub(super) struct Chrome {
    panel: u32,
    pub(super) control: u32,
    hot: u32,
    edge: u32,
    pub(super) text: u32,
    muted: u32,
    accent: u32,
    danger: u32,
}
impl Data {
    pub(super) fn theme(&self) -> Option<neuro_mini_ui::theme::Graphite> {
        self.draft_form
            .as_ref()
            .map(|f| f.theme())
            .or_else(|| unsafe { crate::desktop::modal_shell::theme(self.modal_owner) })
    }
    pub(super) fn chrome(&self) -> Chrome {
        if let Some(theme) = self.theme() {
            let c = theme.colors();
            Chrome {
                panel: c.panel,
                control: c.control,
                hot: c.hot,
                edge: c.edge,
                text: c.text,
                muted: c.muted,
                accent: c.accent,
                danger: neuro_mini_ui::theme::Feedback::Danger.ink(theme),
            }
        } else {
            Chrome {
                panel: skin::panel(),
                control: skin::control(),
                hot: skin::hot(),
                edge: skin::edge(),
                text: skin::text(),
                muted: skin::muted(),
                accent: skin::accent(),
                danger: skin::danger(),
            }
        }
    }
}

pub(super) fn color_ref(c: u32) -> COLORREF {
    COLORREF(((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff))
}

pub(super) fn d2d_color(c: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 0xff) as f32 / 255.0,
        g: ((c >> 8) & 0xff) as f32 / 255.0,
        b: (c & 0xff) as f32 / 255.0,
        a,
    }
}

pub(super) fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| {
        let av = ((a >> s) & 0xff) as f32;
        let bv = ((b >> s) & 0xff) as f32;
        (av + (bv - av) * t.clamp(0.0, 1.0)).round() as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

pub(super) fn pack_rgba_over_checker(c: Rgba, x: i32, y: i32) -> u32 {
    let checker = if ((x / 4) + (y / 4)) % 2 == 0 {
        0x9ca3af
    } else {
        0xd1d5db
    };
    let packed = ((c.r as u32) << 16) | ((c.g as u32) << 8) | (c.b as u32);
    mix_rgb(checker, packed, c.a as f32 / 255.0)
}

pub(super) struct Renderer {
    pub _factory: ID2D1Factory,
    pub target: ID2D1DCRenderTarget,
}

impl Renderer {
    pub unsafe fn new() -> Result<Self> {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        })?;
        Ok(Self {
            _factory: factory,
            target,
        })
    }
}

pub(super) struct Offscreen {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
}

impl Offscreen {
    pub unsafe fn new(ref_dc: HDC, w: i32, h: i32) -> Result<Self> {
        let dc = CreateCompatibleDC(Some(ref_dc));
        if dc.is_invalid() {
            return Err(Error::from_win32());
        }
        let bmp = CreateCompatibleBitmap(ref_dc, w.max(1), h.max(1));
        if bmp.is_invalid() {
            let _ = DeleteDC(dc);
            return Err(Error::from_win32());
        }
        let old = SelectObject(dc, HGDIOBJ(bmp.0));
        Ok(Self { dc, bmp, old })
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

pub(super) unsafe fn blit_gradient(
    dc: HDC,
    dest: RECT,
    w: i32,
    h: i32,
    mut pixel: impl FnMut(i32, i32) -> u32,
) -> Result<()> {
    let buf: Vec<u32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| pixel(x, y))
        .collect();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let ok = StretchDIBits(
        dc,
        dest.left,
        dest.top,
        dest.right - dest.left,
        dest.bottom - dest.top,
        0,
        0,
        w,
        h,
        Some(buf.as_ptr().cast()),
        &info,
        DIB_RGB_COLORS,
        SRCCOPY,
    );
    if ok == 0 || ok == GDI_ERROR {
        return Err(Error::new(E_FAIL, "Color picker gradient blit failed"));
    }
    Ok(())
}

pub(super) unsafe fn draw_gdi_text(dc: HDC, font: HFONT, mut r: RECT, text: &str, ink: u32) {
    let old = SelectObject(dc, HGDIOBJ(font.0));
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, color_ref(ink));
    let mut units: Vec<u16> = text.encode_utf16().collect();
    DrawTextW(
        dc,
        &mut units,
        &mut r,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    SelectObject(dc, old);
}

pub(super) fn rrect(r: RECT, rad: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: r.left as f32 + 0.5,
            top: r.top as f32 + 0.5,
            right: r.right as f32 - 0.5,
            bottom: r.bottom as f32 - 0.5,
        },
        radiusX: rad,
        radiusY: rad,
    }
}

pub(super) unsafe fn shell(d: &Data, dc: HDC) -> Result<()> {
    let chrome = d.chrome();
    let lay: Layout = d.layout;
    let (w, h) = (
        lay.screen.right - lay.screen.left,
        lay.screen.bottom - lay.screen.top,
    );
    let s = lay.dpi as f32 / 96.0;
    let buf = Offscreen::new(dc, w, h)?;
    let out = buf.dc;
    let v = d.value.get();
    let full = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };

    d.renderer.target.BindDC(out, &full)?;
    d.renderer.target.BeginDraw();
    d.renderer.target.Clear(Some(&d2d_color(chrome.panel, 1.0)));
    let brush = d
        .renderer
        .target
        .CreateSolidColorBrush(&d2d_color(chrome.edge, 1.0), None)?;
    let body_top = if lay.above { 0.5 * s } else { 6.0 * s };
    let body_bot = if lay.above {
        h as f32 - 6.0 * s
    } else {
        h as f32 - 0.5 * s
    };
    let shell_rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: 0.5 * s,
            top: body_top,
            right: w as f32 - 0.5 * s,
            bottom: body_bot,
        },
        radiusX: 8.0 * s,
        radiusY: 8.0 * s,
    };
    d.renderer
        .target
        .DrawRoundedRectangle(&shell_rr, &brush, s, None);
    let px_ptr = lay.pointer_x as f32;
    let (tip_base_y, tip_apex_y) = if lay.above {
        (body_bot, h as f32 - 0.5 * s)
    } else {
        (body_top, 0.5 * s)
    };
    brush.SetColor(&d2d_color(chrome.panel, 1.0));
    d.renderer.target.DrawLine(
        D2D_POINT_2F {
            x: px_ptr - 4.5 * s,
            y: tip_base_y,
        },
        D2D_POINT_2F {
            x: px_ptr + 4.5 * s,
            y: tip_base_y,
        },
        &brush,
        2.0 * s,
        None,
    );
    brush.SetColor(&d2d_color(chrome.edge, 1.0));
    for (ax, ay, bx, by) in [
        (px_ptr - 5.0 * s, tip_base_y, px_ptr, tip_apex_y),
        (px_ptr, tip_apex_y, px_ptr + 5.0 * s, tip_base_y),
    ] {
        d.renderer.target.DrawLine(
            D2D_POINT_2F { x: ax, y: ay },
            D2D_POINT_2F { x: bx, y: by },
            &brush,
            s,
            None,
        );
    }

    use super::controls::{ID_B, ID_G, ID_HEX, ID_PERCENT, ID_R};
    use windows::Win32::UI::{
        Input::KeyboardAndMouse::GetFocus, WindowsAndMessaging::GetDlgCtrlID,
    };
    let focus = GetFocus();
    let focused = if focus.is_invalid() {
        0
    } else {
        GetDlgCtrlID(focus)
    };
    let mut frames = Vec::new();
    match d.mode.get() {
        super::value::CodeMode::Hex => frames.push((ID_HEX, lay.to_px(lay.hex_frame()))),
        super::value::CodeMode::Rgb => frames.extend(
            [ID_R, ID_G, ID_B]
                .into_iter()
                .zip(lay.rgb_frames().map(|f| lay.to_px(f))),
        ),
    }
    if let Some(pf) = lay.percent_frame() {
        frames.push((ID_PERCENT, lay.to_px(pf)));
    }
    for (id, fr) in frames {
        let rr = rrect(fr, 4.0 * s);
        brush.SetColor(&d2d_color(chrome.control, 1.0));
        d.renderer.target.FillRoundedRectangle(&rr, &brush);
        brush.SetColor(&d2d_color(
            if focused == id {
                chrome.accent
            } else {
                chrome.edge
            },
            1.0,
        ));
        d.renderer.target.DrawRoundedRectangle(&rr, &brush, s, None);
    }
    let div_y = px(lay.body_top() + 184, lay.dpi) as f32 + 0.5;
    d.renderer.target.DrawLine(
        D2D_POINT_2F {
            x: px(10, lay.dpi) as f32,
            y: div_y,
        },
        D2D_POINT_2F {
            x: px(238, lay.dpi) as f32,
            y: div_y,
        },
        &brush,
        s,
        None,
    );
    d.renderer.target.EndDraw(None, None)?;

    let sv_px = lay.to_px(lay.sv());
    blit_gradient(out, sv_px, 228, 96, |x, y| {
        let (r, g, b) = (super::value::Hsva {
            h: v.h,
            s: x as f32 / 227.0,
            v: 1.0 - y as f32 / 95.0,
            a: 1.0,
        })
        .rgb();
        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    })?;
    let hue_dip = lay.hue_bar();
    let hue_px = lay.to_px(hue_dip);
    let hw = (hue_dip.right - hue_dip.left).max(2);
    blit_gradient(out, hue_px, hw, 10, |x, _| {
        let (r, g, b) = (super::value::Hsva {
            h: x as f32 / (hw - 1) as f32 * 360.0,
            s: 1.0,
            v: 1.0,
            a: 1.0,
        })
        .rgb();
        ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
    })?;
    if let Some(alpha_dip) = lay.alpha_bar() {
        let alpha_px = lay.to_px(alpha_dip);
        let aw = (alpha_dip.right - alpha_dip.left).max(2);
        let (cr, cg, cb) = v.rgb();
        blit_gradient(out, alpha_px, aw, 10, |x, y| {
            let a = ((x as f32 / (aw - 1) as f32) * 255.0).round() as u8;
            pack_rgba_over_checker(
                Rgba {
                    r: cr,
                    g: cg,
                    b: cb,
                    a,
                },
                x,
                y,
            )
        })?;
    }

    d.renderer.target.BindDC(out, &full)?;
    d.renderer.target.BeginDraw();
    let brush = d
        .renderer
        .target
        .CreateSolidColorBrush(&d2d_color(chrome.edge, 1.0), None)?;
    d.renderer
        .target
        .DrawRoundedRectangle(&rrect(sv_px, 4.0 * s), &brush, s, None);
    d.renderer
        .target
        .DrawRoundedRectangle(&rrect(hue_px, 4.5 * s), &brush, s, None);
    if let Some(ad) = lay.alpha_bar() {
        d.renderer
            .target
            .DrawRoundedRectangle(&rrect(lay.to_px(ad), 4.5 * s), &brush, s, None);
    }
    let sv_pt = D2D_POINT_2F {
        x: sv_px.left as f32 + v.s.clamp(0.0, 1.0) * (sv_px.right - sv_px.left) as f32,
        y: sv_px.top as f32 + (1.0 - v.v.clamp(0.0, 1.0)) * (sv_px.bottom - sv_px.top) as f32,
    };
    brush.SetColor(&d2d_color(0x000000, 0.55));
    d.renderer.target.DrawEllipse(
        &D2D1_ELLIPSE {
            point: sv_pt,
            radiusX: 6.2 * s,
            radiusY: 6.2 * s,
        },
        &brush,
        1.5 * s,
        None,
    );
    brush.SetColor(&d2d_color(0xffffff, 1.0));
    d.renderer.target.DrawEllipse(
        &D2D1_ELLIPSE {
            point: sv_pt,
            radiusX: 5.0 * s,
            radiusY: 5.0 * s,
        },
        &brush,
        2.0 * s,
        None,
    );

    for (bar, norm) in
        std::iter::once((hue_px, v.h / 360.0)).chain(lay.alpha_bar().map(|ad| (lay.to_px(ad), v.a)))
    {
        let pt = D2D_POINT_2F {
            x: bar.left as f32 + norm.clamp(0.0, 1.0) * (bar.right - bar.left) as f32,
            y: (bar.top + bar.bottom) as f32 * 0.5,
        };
        let ell = D2D1_ELLIPSE {
            point: pt,
            radiusX: 5.5 * s,
            radiusY: 5.5 * s,
        };
        brush.SetColor(&d2d_color(0xffffff, 1.0));
        d.renderer.target.FillEllipse(&ell, &brush);
        brush.SetColor(&d2d_color(0x090c11, 0.75));
        d.renderer.target.DrawEllipse(&ell, &brush, 1.2 * s, None);
    }
    d.renderer.target.EndDraw(None, None)?;

    if let Some(pf) = lay.percent_frame() {
        let mut unit_rc = lay.to_px(pf);
        unit_rc.left = unit_rc.right - px(16, lay.dpi);
        draw_gdi_text(out, d.small_font, unit_rc, "%", chrome.muted);
    }
    BitBlt(dc, 0, 0, w, h, Some(out), 0, 0, SRCCOPY)?;
    Ok(())
}
