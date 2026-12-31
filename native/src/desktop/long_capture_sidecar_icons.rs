//! Pure Direct2D `16x16` DIP vector icon renderer for the `Ctrl+3` 240 DIP non-activating
//! long-capture sidecar toolbar and minimap status badges (zero text/letter buttons).
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop::capture_input::long_capture_dialog) enum SidecarIcon {
    Magnet,
    Sticky,
    CropMaxRect,
    CropTransparent,
    CropBgFill,
    FinishCheck,
    CancelX,
    StackFrames,
    Arrow(usize),
}

fn d2d_color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn draw_icon(
    dc: HDC,
    rc: RECT,
    icon: SidecarIcon,
    rgb: u32,
    bg: u32,
) -> bool {
    let (bw, bh) = (rc.right - rc.left, rc.bottom - rc.top);
    if bw <= 4 || bh <= 4 {
        return false;
    }
    let Ok(factory) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
    else {
        return false;
    };
    let mut props = D2D1_RENDER_TARGET_PROPERTIES::default();
    props.r#type = D2D1_RENDER_TARGET_TYPE_SOFTWARE;
    // The host passes physical-pixel rectangles, already scaled for the window DPI.
    props.dpiX = 96.;
    props.dpiY = 96.;
    props.pixelFormat.format = DXGI_FORMAT_B8G8R8A8_UNORM;
    props.pixelFormat.alphaMode = D2D1_ALPHA_MODE_IGNORE;
    let Ok(target) = factory.CreateDCRenderTarget(&props) else {
        return false;
    };
    if target.BindDC(dc, &rc).is_err() {
        return false;
    }
    let Ok(brush) = target.CreateSolidColorBrush(&d2d_color(rgb), None) else {
        return false;
    };
    let mut sp = D2D1_STROKE_STYLE_PROPERTIES::default();
    sp.startCap = D2D1_CAP_STYLE_ROUND;
    sp.endCap = D2D1_CAP_STYLE_ROUND;
    sp.lineJoin = D2D1_LINE_JOIN_ROUND;
    let Ok(stroke) = factory.CreateStrokeStyle(&sp, None) else {
        return false;
    };
    let s = (bw.min(bh) as f32 * 0.84) / 16.0;
    let (ox, oy) = ((bw as f32 - 16.0 * s) * 0.5, (bh as f32 - 16.0 * s) * 0.5);
    // Even-sized arrow boxes straddle two pixels; keep the shaft solid at 96 DPI.
    let min_width = if matches!(icon, SidecarIcon::Arrow(_)) {
        2.0
    } else {
        1.05
    };
    let sw = (1.45 * s).max(min_width);
    let pt = |x: f32, y: f32| D2D_POINT_2F {
        x: ox + x * s,
        y: oy + y * s,
    };
    let line = |x1: f32, y1: f32, x2: f32, y2: f32| {
        target.DrawLine(pt(x1, y1), pt(x2, y2), &brush, sw, &stroke)
    };
    let rect = |l: f32, t: f32, r: f32, b: f32| D2D_RECT_F {
        left: ox + l * s,
        top: oy + t * s,
        right: ox + r * s,
        bottom: oy + b * s,
    };

    target.BeginDraw();
    target.Clear(Some(&d2d_color(bg)));
    match icon {
        SidecarIcon::Arrow(id) => {
            let (dx, dy) = match id {
                108 => (0., -1.),
                109 => (-1., 0.),
                110 => (1., 0.),
                _ => (0., 1.),
            };
            let (x, y) = (8. + dx * 5., 8. + dy * 5.);
            line(8. - dx * 5., 8. - dy * 5., x, y);
            for sign in [-1., 1.] {
                line(x, y, 8. + dx + sign * dy * 4., 8. + dy + sign * dx * 4.);
            }
        }
        SidecarIcon::Magnet => {
            for (x, y) in [(2., 9.), (5., 9.), (11., 9.), (14., 9.)] {
                line(x, 2., x, y);
            }
            for x in [2., 11.] {
                line(x, 2., x + 3., 2.);
                line(x, 5., x + 3., 5.);
            }
            for (x, y, r) in [(2., 9., 6.), (5., 9., 3.)] {
                let mut a = (x, y);
                for i in 1..=12 {
                    let t = i as f32 * std::f32::consts::PI / 12.;
                    let b = (8. - r * t.cos(), y + r * t.sin());
                    line(a.0, a.1, b.0, b.1);
                    a = b;
                }
            }
        }
        SidecarIcon::Sticky => {
            // Window frame with highlighted sticky header bar and slash-filter diagonal.
            target.DrawRectangle(&rect(2.5, 3.0, 13.5, 13.0), &brush, sw, &stroke);
            target.FillRectangle(&rect(2.5, 3.0, 13.5, 6.0), &brush);
            line(3.5, 13.5, 12.5, 7.5);
        }
        SidecarIcon::CropMaxRect => {
            // Solid inner crop rectangle (zero holes).
            target.DrawRectangle(&rect(2.2, 2.2, 13.8, 13.8), &brush, sw * 0.75, &stroke);
            target.FillRectangle(&rect(4.6, 4.6, 11.4, 11.4), &brush);
        }
        SidecarIcon::CropTransparent => {
            // Full envelope with checkerboard hole squares in corner.
            target.DrawRectangle(&rect(2.2, 2.2, 13.8, 13.8), &brush, sw, &stroke);
            target.FillRectangle(&rect(9.2, 2.8, 11.2, 4.8), &brush);
            target.FillRectangle(&rect(11.2, 4.8, 13.2, 6.8), &brush);
        }
        SidecarIcon::CropBgFill => {
            // Full envelope with filled corner triangle/bucket dot.
            target.DrawRectangle(&rect(2.2, 2.2, 13.8, 13.8), &brush, sw, &stroke);
            target.FillRectangle(&rect(9.0, 2.8, 13.2, 7.0), &brush);
            target.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt(6.2, 10.2),
                    radiusX: 2.0 * s,
                    radiusY: 2.0 * s,
                },
                &brush,
                sw,
                &stroke,
            );
        }
        SidecarIcon::FinishCheck => {
            line(3.0, 8.5, 6.5, 12.2);
            line(6.5, 12.2, 13.2, 4.2);
        }
        SidecarIcon::CancelX => {
            line(4.0, 4.0, 12.0, 12.0);
            line(12.0, 4.0, 4.0, 12.0);
        }
        SidecarIcon::StackFrames => {
            target.DrawRectangle(&rect(2.2, 2.6, 10.4, 10.4), &brush, sw, &stroke);
            line(5.6, 12.8, 13.2, 12.8);
            line(13.2, 12.8, 13.2, 5.4);
        }
    }
    target.EndDraw(None, None).is_ok()
}
