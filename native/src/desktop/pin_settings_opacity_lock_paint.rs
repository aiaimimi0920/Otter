//! Direct2D owner-draw padlock glyph for the inline PinSettings opacity-floor lock toggle button.
use windows::{
    core::Result,
    Win32::{
        Graphics::{
            Direct2D::{Common::*, *},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        },
        UI::{Controls::DRAWITEMSTRUCT, Input::KeyboardAndMouse::IsWindowEnabled},
    },
};

pub(super) unsafe fn paint_lock_button(
    draw: &DRAWITEMSTRUCT,
    locked: bool,
    hot: bool,
) -> Result<()> {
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
    let w = (draw.rcItem.right - draw.rcItem.left).max(1) as f32;
    let h = (draw.rcItem.bottom - draw.rcItem.top).max(1) as f32;
    let s = (w.min(h) / 20.0).max(0.75);
    let enabled = IsWindowEnabled(draw.hwndItem).as_bool();
    let pressed = (draw.itemState.0 & 1) != 0;
    let rgb = |hex: u32, a: f32| D2D1_COLOR_F {
        r: ((hex >> 16) & 255) as f32 / 255.0,
        g: ((hex >> 8) & 255) as f32 / 255.0,
        b: (hex & 255) as f32 / 255.0,
        a,
    };
    let shackle = build_shackle(&factory, w * 0.5, h * 0.5, s, locked)?;
    target.BindDC(draw.hDC, &draw.rcItem)?;
    let (surface, latched, accent, hover, muted, text) = {
        let c = crate::desktop::strip_theme::current().colors();
        (c.panel, c.control, c.accent, c.hot, c.muted, c.text)
    };
    let brush = target.CreateSolidColorBrush(&rgb(surface, 1.0), None)?;
    target.BeginDraw();
    target.Clear(Some(&rgb(surface, 1.0)));
    let face = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: 1.0 * s,
            top: 1.0 * s,
            right: w - 1.0 * s,
            bottom: h - 1.0 * s,
        },
        radiusX: 3.5 * s,
        radiusY: 3.5 * s,
    };
    if locked {
        brush.SetColor(&rgb(latched, if enabled { 1.0 } else { 0.5 }));
        target.FillRoundedRectangle(&face, &brush);
        brush.SetColor(&rgb(accent, if enabled { 0.9 } else { 0.4 }));
        target.DrawRoundedRectangle(&face, &brush, 1.0 * s, None);
    } else if (hot || pressed) && enabled {
        brush.SetColor(&rgb(hover, 1.0));
        target.FillRoundedRectangle(&face, &brush);
        brush.SetColor(&rgb(muted, 0.45));
        target.DrawRoundedRectangle(&face, &brush, 1.0 * s, None);
    } else {
        brush.SetColor(&rgb(muted, 0.24));
        target.DrawRoundedRectangle(&face, &brush, 0.9 * s, None);
    }
    let ink = if !enabled {
        rgb(muted, 0.45)
    } else if locked {
        rgb(accent, 1.0)
    } else if hot {
        rgb(text, 1.0)
    } else {
        rgb(muted, 1.0)
    };
    brush.SetColor(&ink);
    let (cx, cy) = (w * 0.5, h * 0.5);
    let body = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: cx - 4.1 * s,
            top: cy - 0.3 * s,
            right: cx + 4.1 * s,
            bottom: cy + 5.1 * s,
        },
        radiusX: 1.2 * s,
        radiusY: 1.2 * s,
    };
    target.DrawRoundedRectangle(&body, &brush, 1.35 * s, None);
    target.DrawGeometry(&shackle, &brush, 1.35 * s, None);
    target.EndDraw(None, None)
}

unsafe fn build_shackle(
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    locked: bool,
) -> Result<ID2D1PathGeometry> {
    let path = factory.CreatePathGeometry()?;
    let sink = path.Open()?;
    sink.BeginFigure(
        D2D_POINT_2F {
            x: cx - 2.3 * s,
            y: cy - 0.3 * s,
        },
        D2D1_FIGURE_BEGIN_HOLLOW,
    );
    sink.AddLine(D2D_POINT_2F {
        x: cx - 2.3 * s,
        y: cy - 2.7 * s,
    });
    sink.AddArc(&D2D1_ARC_SEGMENT {
        point: D2D_POINT_2F {
            x: if locked { cx + 2.3 * s } else { cx + 2.0 * s },
            y: if locked { cy - 2.7 * s } else { cy - 3.6 * s },
        },
        size: D2D_SIZE_F {
            width: 2.3 * s,
            height: 2.3 * s,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: D2D1_ARC_SIZE_SMALL,
    });
    if locked {
        sink.AddLine(D2D_POINT_2F {
            x: cx + 2.3 * s,
            y: cy - 0.3 * s,
        });
    }
    sink.EndFigure(D2D1_FIGURE_END_OPEN);
    sink.Close()?;
    Ok(path)
}
