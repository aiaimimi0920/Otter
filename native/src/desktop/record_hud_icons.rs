//! Direct2D antialiased vector icons and Pin-Strip shell dividers for Region Recording 2.0 HUD,
//! matching `neuro_mini_ui` (`钉图编辑栏`) stroke weight, corner geometry, and visual language.
use std::cell::RefCell;
use windows::Win32::{
    Foundation::*,
    Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        Gdi::*,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HudIcon {
    Trim,
    DirectMp4,
    AutoZoom,
    Fullscreen,
    FollowCursor { locked: bool },
    Speaker { on: bool },
    Mic { on: bool },
    Webcam { on: bool },
    Ripple,
    Keycap,
    Timer3s,
    BoardPen,
    Pause,
    Play,
    Close,
}

struct D2dIconTarget {
    target: ID2D1DCRenderTarget,
    factory: ID2D1Factory,
    stroke: ID2D1StrokeStyle,
}

thread_local! {
    static D2D_TARGET: RefCell<Option<D2dIconTarget>> = const { RefCell::new(None) };
}

fn d2d_color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

unsafe fn ensure_target() -> Option<D2dIconTarget> {
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
    let mut props = D2D1_RENDER_TARGET_PROPERTIES::default();
    props.r#type = D2D1_RENDER_TARGET_TYPE_SOFTWARE;
    // The slot is already in physical pixels. Do not apply the desktop DPI twice.
    props.dpiX = 96.;
    props.dpiY = 96.;
    props.pixelFormat.format = DXGI_FORMAT_B8G8R8A8_UNORM;
    props.pixelFormat.alphaMode = D2D1_ALPHA_MODE_IGNORE;
    let target = factory.CreateDCRenderTarget(&props).ok()?;
    let mut sp = D2D1_STROKE_STYLE_PROPERTIES::default();
    sp.startCap = D2D1_CAP_STYLE_ROUND;
    sp.endCap = D2D1_CAP_STYLE_ROUND;
    sp.lineJoin = D2D1_LINE_JOIN_ROUND;
    sp.miterLimit = 3.0;
    let stroke = factory.CreateStrokeStyle(&sp, None).ok()?;
    Some(D2dIconTarget {
        target,
        stroke,
        factory,
    })
}

pub(super) unsafe fn draw_icon(dc: HDC, box_rc: RECT, icon: HudIcon, rgb: u32, bg: u32) -> bool {
    let (bw, bh) = (box_rc.right - box_rc.left, box_rc.bottom - box_rc.top);
    if bw <= 4 || bh <= 4 {
        return false;
    }
    D2D_TARGET.with(|slot| {
        let mut borrow = slot.borrow_mut();
        if borrow.is_none() {
            *borrow = ensure_target();
        }
        let Some(d2d) = borrow.as_ref() else {
            return false;
        };
        if d2d.target.BindDC(dc, &box_rc).is_err() {
            return false;
        }
        let Ok(brush) = d2d.target.CreateSolidColorBrush(&d2d_color(rgb), None) else {
            return false;
        };
        let s = (bw.min(bh) as f32 * 0.94) / 24.0;
        let (ox, oy) = ((bw as f32 - 24.0 * s) * 0.5, (bh as f32 - 24.0 * s) * 0.5);
        let sw = (1.75 * s).max(1.15);
        let pt = |x: f32, y: f32| D2D_POINT_2F {
            x: ox + x * s,
            y: oy + y * s,
        };
        let rr = |l: f32, t: f32, r: f32, b: f32, rad: f32| D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: ox + l * s,
                top: oy + t * s,
                right: ox + r * s,
                bottom: oy + b * s,
            },
            radiusX: rad * s,
            radiusY: rad * s,
        };
        let el = |x: f32, y: f32, rad: f32| D2D1_ELLIPSE {
            point: pt(x, y),
            radiusX: rad * s,
            radiusY: rad * s,
        };
        let line = |x1, y1, x2, y2| {
            d2d.target
                .DrawLine(pt(x1, y1), pt(x2, y2), &brush, sw, &d2d.stroke)
        };
        let draw_rr = |l, t, r, b, rad| {
            d2d.target
                .DrawRoundedRectangle(&rr(l, t, r, b, rad), &brush, sw, &d2d.stroke)
        };
        let draw_el = |x, y, rad, scale_w: f32| {
            d2d.target
                .DrawEllipse(&el(x, y, rad), &brush, sw * scale_w, &d2d.stroke)
        };
        let poly = |xy: &[f32], closed: bool| {
            let n = xy.len() / 2;
            for i in 0..n.saturating_sub(1) {
                line(xy[i * 2], xy[i * 2 + 1], xy[i * 2 + 2], xy[i * 2 + 3]);
            }
            if closed && n > 2 {
                line(xy[(n - 1) * 2], xy[(n - 1) * 2 + 1], xy[0], xy[1]);
            }
        };

        d2d.target.BeginDraw();
        d2d.target.Clear(Some(&d2d_color(bg)));
        match icon {
            HudIcon::Trim => {
                draw_rr(3.5, 6.0, 20.5, 18.0, 2.2);
                for x in [8.5, 15.5] {
                    line(x, 4.2, x, 19.8);
                    line(x - 1.5, 4.2, x + 1.5, 4.2);
                    line(x - 1.5, 19.8, x + 1.5, 19.8);
                }
            }
            HudIcon::DirectMp4 => poly(
                &[
                    13.2, 3.8, 7.2, 12.6, 12.2, 12.6, 10.8, 20.2, 16.8, 11.4, 11.8, 11.4,
                ],
                true,
            ),
            HudIcon::AutoZoom => {
                draw_el(10.5, 10.5, 5.8, 1.0);
                line(14.8, 14.8, 19.6, 19.6);
                line(10.5, 7.8, 10.5, 13.2);
                line(7.8, 10.5, 13.2, 10.5);
            }
            HudIcon::Fullscreen => {
                for (x, dx) in [(4.5, 4.2), (19.5, -4.2)] {
                    for (y, dy) in [(4.5, 4.2), (19.5, -4.2)] {
                        line(x, y, x + dx, y);
                        line(x, y, x, y + dy);
                    }
                }
            }
            HudIcon::FollowCursor { locked } => {
                draw_el(12.0, 12.0, 6.2, 1.0);
                for (x1, y1, x2, y2) in [
                    (12.0, 3.2, 12.0, 6.0),
                    (12.0, 18.0, 12.0, 20.8),
                    (3.2, 12.0, 6.0, 12.0),
                    (18.0, 12.0, 20.8, 12.0),
                ] {
                    line(x1, y1, x2, y2);
                }
                if locked {
                    d2d.target
                        .FillRoundedRectangle(&rr(9.6, 9.6, 14.4, 14.4, 1.0), &brush);
                } else {
                    d2d.target.FillEllipse(&el(12.0, 12.0, 2.0), &brush);
                }
            }
            HudIcon::Webcam { on } => {
                draw_el(12.0, 10.6, 5.8, 1.0);
                d2d.target.FillEllipse(&el(12.0, 10.6, 2.0), &brush);
                poly(&[7.5, 19.6, 12.0, 16.4, 16.5, 19.6], true);
                if !on {
                    line(5.0, 5.0, 19.0, 19.0);
                }
            }
            HudIcon::Speaker { on } => {
                poly(
                    &[
                        4.5, 9.5, 8.0, 9.5, 12.5, 5.8, 12.5, 18.2, 8.0, 14.5, 4.5, 14.5,
                    ],
                    true,
                );
                if on {
                    poly(&[15.6, 9.2, 16.8, 12.0, 15.6, 14.8], false);
                    poly(&[18.2, 6.8, 20.0, 12.0, 18.2, 17.2], false);
                } else {
                    line(15.5, 9.5, 19.8, 14.5);
                    line(19.8, 9.5, 15.5, 14.5);
                }
            }
            HudIcon::Mic { on } => {
                draw_rr(9.2, 3.8, 14.8, 13.2, 2.8);
                poly(
                    &[
                        6.5, 11.2, 6.5, 12.6, 9.2, 16.0, 14.8, 16.0, 17.5, 12.6, 17.5, 11.2,
                    ],
                    false,
                );
                line(12.0, 16.0, 12.0, 19.8);
                line(8.8, 19.8, 15.2, 19.8);
                if !on {
                    line(5.0, 5.0, 19.0, 19.0);
                }
            }
            HudIcon::Ripple => {
                d2d.target.FillEllipse(&el(12.0, 12.0, 2.1), &brush);
                for rad in [5.4, 8.6] {
                    draw_el(12.0, 12.0, rad, 0.9);
                }
            }
            HudIcon::Keycap => {
                draw_rr(3.5, 5.2, 20.5, 18.8, 2.8);
                for x in [7.2, 11.1, 15.0] {
                    line(x, 9.6, x + 1.8, 9.6);
                }
                line(8.0, 14.4, 16.0, 14.4);
            }
            HudIcon::Timer3s => {
                draw_el(12.0, 13.0, 6.8, 1.0);
                line(9.8, 3.8, 14.2, 3.8);
                line(12.0, 3.8, 12.0, 6.0);
                poly(&[12.0, 9.2, 12.0, 13.0, 15.2, 14.5], false);
            }
            HudIcon::BoardPen => {
                poly(
                    &[5.0, 19.0, 9.2, 18.0, 18.6, 8.6, 15.4, 5.4, 6.0, 14.8],
                    true,
                );
                line(13.5, 7.3, 16.7, 10.5);
            }
            HudIcon::Pause => {
                for (l, r) in [(5.5, 10.), (14., 18.5)] {
                    d2d.target
                        .FillRoundedRectangle(&rr(l, 4., r, 20., 1.), &brush);
                }
            }
            HudIcon::Play => {
                if let Ok(path) = d2d.factory.CreatePathGeometry() {
                    if let Ok(sink) = path.Open() {
                        sink.BeginFigure(pt(6., 3.5), D2D1_FIGURE_BEGIN_FILLED);
                        sink.AddLine(pt(20., 12.));
                        sink.AddLine(pt(6., 20.5));
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        if sink.Close().is_ok() {
                            d2d.target.FillGeometry(&path, &brush, None);
                        }
                    }
                }
            }
            HudIcon::Close => {
                line(7.2, 7.2, 16.8, 16.8);
                line(16.8, 7.2, 7.2, 16.8);
            }
        }
        d2d.target.EndDraw(None, None).is_ok()
    })
}
