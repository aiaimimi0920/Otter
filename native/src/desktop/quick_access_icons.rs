//! Pure Direct2D `16x16` DIP vector icons for Quick Access cards and ear handle.
//! Zero text labels and zero English letters on any button.
use windows::Win32::Graphics::Direct2D::{
    Common::{
        D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D_POINT_2F,
        D2D_RECT_F,
    },
    ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory, ID2D1StrokeStyle, D2D1_CAP_STYLE_ROUND,
    D2D1_ELLIPSE, D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
};

unsafe fn round_style(factory: &ID2D1Factory) -> Option<ID2D1StrokeStyle> {
    factory
        .CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            },
            None,
        )
        .ok()
}

unsafe fn line(
    rt: &ID2D1DCRenderTarget,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    brush: &ID2D1Brush,
    w: f32,
    style: Option<&ID2D1StrokeStyle>,
) {
    rt.DrawLine(
        D2D_POINT_2F { x: x0, y: y0 },
        D2D_POINT_2F { x: x1, y: y1 },
        brush,
        w,
        style,
    );
}

unsafe fn stroke_poly(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    pts: &[(f32, f32)],
    closed: bool,
    brush: &ID2D1Brush,
    w: f32,
    style: Option<&ID2D1StrokeStyle>,
) {
    if pts.len() < 2 {
        return;
    }
    let Ok(geo) = factory.CreatePathGeometry() else {
        return;
    };
    let Ok(sink) = geo.Open() else {
        return;
    };
    sink.BeginFigure(
        D2D_POINT_2F {
            x: pts[0].0,
            y: pts[0].1,
        },
        D2D1_FIGURE_BEGIN_HOLLOW,
    );
    for &(x, y) in &pts[1..] {
        sink.AddLine(D2D_POINT_2F { x, y });
    }
    sink.EndFigure(if closed {
        D2D1_FIGURE_END_CLOSED
    } else {
        D2D1_FIGURE_END_OPEN
    });
    if sink.Close().is_ok() {
        rt.DrawGeometry(&geo, brush, w, style);
    }
}

/// Diagonal pushpin icon (Pin to desktop).
pub(super) unsafe fn draw_pin(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let st_ref = st.as_ref();
    let w = (1.35 * s).max(1.0);
    let p = |dx: f32, dy: f32| (cx + dx * s, cy + dy * s);
    let head = [
        p(0.6, -5.6),
        p(5.6, -0.6),
        p(3.8, 1.2),
        p(2.2, 0.2),
        p(-0.2, 2.2),
        p(0.8, 4.0),
        p(-0.8, 5.6),
        p(-5.6, 0.8),
        p(-4.0, -0.8),
        p(-2.2, 0.2),
        p(0.0, -2.2),
        p(-1.2, -3.8),
    ];
    stroke_poly(rt, factory, &head[..6], false, brush, w, st_ref);
    let needle = [p(-2.1, 2.1), p(-5.6, 5.6)];
    line(
        rt,
        needle[0].0,
        needle[0].1,
        needle[1].0,
        needle[1].1,
        brush,
        w,
        st_ref,
    );
    let body = [p(-0.8, -4.6), p(4.6, 0.8), p(1.4, 2.2), p(-2.2, -1.4)];
    stroke_poly(rt, factory, &body, true, brush, w, st_ref);
    line(
        rt,
        p(1.2, -4.8).0,
        p(1.2, -4.8).1,
        p(4.8, -1.2).0,
        p(4.8, -1.2).1,
        brush,
        w,
        st_ref,
    );
}

/// Diagonal pencil + nib icon (Pin & Edit).
pub(super) unsafe fn draw_pencil(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let st_ref = st.as_ref();
    let w = (1.35 * s).max(1.0);
    let p = |dx: f32, dy: f32| (cx + dx * s, cy + dy * s);
    let poly = [
        p(-5.2, 5.2),
        p(-4.6, 2.0),
        p(2.6, -5.2),
        p(5.2, -2.6),
        p(-2.0, 4.6),
    ];
    stroke_poly(rt, factory, &poly, true, brush, w, st_ref);
    line(
        rt,
        p(1.0, -3.6).0,
        p(1.0, -3.6).1,
        p(3.6, -1.0).0,
        p(3.6, -1.0).1,
        brush,
        w,
        st_ref,
    );
}

/// 4-corner scan frame with horizontal text lines (Offline OCR — zero letters).
pub(super) unsafe fn draw_ocr_scan(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let st_ref = st.as_ref();
    let w = (1.35 * s).max(1.0);
    let h = 5.4 * s;
    let c = 2.6 * s;
    stroke_poly(
        rt,
        factory,
        &[(cx - h, cy - h + c), (cx - h, cy - h), (cx - h + c, cy - h)],
        false,
        brush,
        w,
        st_ref,
    );
    stroke_poly(
        rt,
        factory,
        &[(cx + h - c, cy - h), (cx + h, cy - h), (cx + h, cy - h + c)],
        false,
        brush,
        w,
        st_ref,
    );
    stroke_poly(
        rt,
        factory,
        &[(cx + h, cy + h - c), (cx + h, cy + h), (cx + h - c, cy + h)],
        false,
        brush,
        w,
        st_ref,
    );
    stroke_poly(
        rt,
        factory,
        &[(cx - h + c, cy + h), (cx - h, cy + h), (cx - h, cy + h - c)],
        false,
        brush,
        w,
        st_ref,
    );
    line(
        rt,
        cx - 2.8 * s,
        cy - 1.6 * s,
        cx + 2.8 * s,
        cy - 1.6 * s,
        brush,
        w,
        st_ref,
    );
    line(
        rt,
        cx - 2.8 * s,
        cy + 1.4 * s,
        cx + 1.4 * s,
        cy + 1.4 * s,
        brush,
        w,
        st_ref,
    );
}

/// Overlapping sheets icon (Copy image).
pub(super) unsafe fn draw_copy_sheets(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let w = (1.3 * s).max(1.0);
    let front = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: cx - 1.2 * s,
            top: cy - 1.6 * s,
            right: cx + 5.2 * s,
            bottom: cy + 5.4 * s,
        },
        radiusX: 1.1 * s,
        radiusY: 1.1 * s,
    };
    rt.DrawRoundedRectangle(&front, brush, w, st.as_ref());
    let back = [
        (cx + 1.6 * s, cy - 3.6 * s),
        (cx + 1.6 * s, cy - 5.2 * s),
        (cx - 5.2 * s, cy - 5.2 * s),
        (cx - 5.2 * s, cy + 1.8 * s),
        (cx - 3.2 * s, cy + 1.8 * s),
    ];
    stroke_poly(rt, factory, &back, false, brush, w, st.as_ref());
}

/// Crisp checkmark icon (Copy confirmation flash).
pub(super) unsafe fn draw_check(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let pts = [
        (cx - 4.6 * s, cy + 0.2 * s),
        (cx - 1.4 * s, cy + 3.6 * s),
        (cx + 4.8 * s, cy - 3.4 * s),
    ];
    stroke_poly(
        rt,
        factory,
        &pts,
        false,
        brush,
        (1.8 * s).max(1.2),
        st.as_ref(),
    );
}

/// Tray + downward arrow icon (Quick save).
pub(super) unsafe fn draw_quick_save(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let st_ref = st.as_ref();
    let w = (1.35 * s).max(1.0);
    line(rt, cx, cy - 5.2 * s, cx, cy + 1.6 * s, brush, w, st_ref);
    stroke_poly(
        rt,
        factory,
        &[
            (cx - 2.9 * s, cy - 1.2 * s),
            (cx, cy + 1.8 * s),
            (cx + 2.9 * s, cy - 1.2 * s),
        ],
        false,
        brush,
        w,
        st_ref,
    );
    stroke_poly(
        rt,
        factory,
        &[
            (cx - 5.2 * s, cy + 2.2 * s),
            (cx - 5.2 * s, cy + 5.0 * s),
            (cx + 5.2 * s, cy + 5.0 * s),
            (cx + 5.2 * s, cy + 2.2 * s),
        ],
        false,
        brush,
        w,
        st_ref,
    );
}

/// Crisp `×` icon (Delete to Recycle Bin).
pub(super) unsafe fn draw_delete_x(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let st_ref = st.as_ref();
    let w = (1.4 * s).max(1.0);
    let r = 4.0 * s;
    line(rt, cx - r, cy - r, cx + r, cy + r, brush, w, st_ref);
    line(rt, cx + r, cy - r, cx - r, cy + r, brush, w, st_ref);
}

/// Padlock icon (Keep open / Lock auto-fold).
pub(super) unsafe fn draw_lock(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    locked: bool,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let st_ref = st.as_ref();
    let w = (1.25 * s).max(1.0);
    let body = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: cx - 3.6 * s,
            top: cy - 0.6 * s,
            right: cx + 3.6 * s,
            bottom: cy + 4.4 * s,
        },
        radiusX: 1.0 * s,
        radiusY: 1.0 * s,
    };
    rt.DrawRoundedRectangle(&body, brush, w, st_ref);
    let shackle_right = if locked { 2.2 * s } else { 3.2 * s };
    let shackle = if locked {
        vec![
            (cx - 2.2 * s, cy - 0.6 * s),
            (cx - 2.2 * s, cy - 3.2 * s),
            (cx, cy - 4.4 * s),
            (cx + shackle_right, cy - 3.2 * s),
            (cx + shackle_right, cy - 0.6 * s),
        ]
    } else {
        vec![
            (cx - 2.2 * s, cy - 0.6 * s),
            (cx - 2.2 * s, cy - 3.4 * s),
            (cx, cy - 4.6 * s),
            (cx + 2.2 * s, cy - 3.4 * s),
        ]
    };
    stroke_poly(rt, factory, &shackle, false, brush, w, st_ref);
    if locked {
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx,
                    y: cy + 1.9 * s,
                },
                radiusX: 0.85 * s,
                radiusY: 0.85 * s,
            },
            brush,
        );
    }
}

/// 3-corner QR finder squares + 2 data dots (zero letters).
pub(super) unsafe fn draw_qr_finder(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    s: f32,
    brush: &ID2D1Brush,
) {
    let w = (1.15 * s).max(1.0);
    let sq = 3.2 * s;
    for (ox, oy) in [(-4.2, -4.2), (1.0, -4.2), (-4.2, 1.0)] {
        rt.DrawRectangle(
            &D2D_RECT_F {
                left: cx + ox * s,
                top: cy + oy * s,
                right: cx + ox * s + sq,
                bottom: cy + oy * s + sq,
            },
            brush,
            w,
            None,
        );
    }
    for (ox, oy) in [(1.0, 1.0), (2.9, 2.9)] {
        rt.FillRectangle(
            &D2D_RECT_F {
                left: cx + ox * s,
                top: cy + oy * s,
                right: cx + (ox + 1.4) * s,
                bottom: cy + (oy + 1.4) * s,
            },
            brush,
        );
    }
}

/// Bidirectional ear chevron (`‹` when `point_left`, `›` otherwise).
pub(super) unsafe fn draw_chevron(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    s: f32,
    point_left: bool,
    brush: &ID2D1Brush,
) {
    let st = round_style(factory);
    let dir = if point_left { 1.0 } else { -1.0 };
    let pts = [
        (cx + 2.0 * dir * s, cy - 3.6 * s),
        (cx - 1.8 * dir * s, cy),
        (cx + 2.0 * dir * s, cy + 3.6 * s),
    ];
    stroke_poly(
        rt,
        factory,
        &pts,
        false,
        brush,
        (1.55 * s).max(1.1),
        st.as_ref(),
    );
}
