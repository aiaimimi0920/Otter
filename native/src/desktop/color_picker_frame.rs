//! Keep native EDIT/BUTTON children on the opaque host. Its exterior is a
//! click-through, per-pixel alpha frame: an HRGN alone can only clip binary pixels.
use super::*;
use crate::desktop::color_dialog::layout::{rect, TIP_HEIGHT};
use crate::software_dib::Bitmap;
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SetWindowDisplayAffinity, UpdateLayeredWindow, ULW_ALPHA,
    WINDOW_DISPLAY_AFFINITY, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_POPUP,
};

fn body(lay: Layout) -> RECT {
    let w = lay.screen.right - lay.screen.left;
    let h = lay.screen.bottom - lay.screen.top;
    rect(
        0,
        px(lay.body_top(), lay.dpi),
        w,
        h - px(TIP_HEIGHT, lay.dpi),
    )
}

// The host and the frame's hole share integral edges, including at 150%.
fn interior(lay: Layout) -> RECT {
    let b = body(lay);
    let pad = px(3, lay.dpi);
    RECT {
        left: pad,
        top: b.top + pad,
        right: b.right - pad,
        bottom: b.bottom - pad,
    }
}

pub(in crate::desktop::color_dialog) unsafe fn install(
    hwnd: HWND,
    d: &Data,
    affinity: u32,
) -> Result<HWND> {
    let r = interior(d.layout);
    let host = CreateRectRgn(r.left, r.top, r.right, r.bottom);
    if host.is_invalid() {
        return Err(Error::from_win32());
    }
    if SetWindowRgn(hwnd, Some(host), false) == 0 {
        let _ = DeleteObject(host.into());
        return Err(Error::new(E_FAIL, "Color picker region unavailable"));
    }
    // Owned, not parented: Win32 destroys this decoration with the popup, even
    // when preparation fails. It never owns a pointer to the Rust dialog state.
    let frame = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("STATIC"),
        w!(""),
        WS_POPUP,
        0,
        0,
        1,
        1,
        Some(hwnd),
        None,
        None,
        None,
    )?;
    if affinity != 0 {
        SetWindowDisplayAffinity(frame, WINDOW_DISPLAY_AFFINITY(affinity))?;
    }
    present(frame, d, &d.chrome())?;
    Ok(frame)
}

pub(super) unsafe fn refresh(d: &Data, chrome: &Chrome) -> Result<()> {
    if let Some((frame, panel, edge)) = d.renderer.frame.get() {
        if (panel, edge) != (chrome.panel, chrome.edge) {
            present(frame, d, chrome)?;
        }
    }
    Ok(())
}

unsafe fn present(frame: HWND, d: &Data, chrome: &Chrome) -> Result<()> {
    let bitmap = bitmap(d, chrome)?;
    let rc = d.layout.screen;
    GdiFlush().ok()?;
    UpdateLayeredWindow(
        frame,
        None,
        Some(&POINT {
            x: rc.left,
            y: rc.top,
        }),
        Some(&SIZE {
            cx: rc.right - rc.left,
            cy: rc.bottom - rc.top,
        }),
        Some(bitmap.dc()),
        Some(&POINT::default()),
        COLORREF(0),
        Some(&BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        }),
        ULW_ALPHA,
    )?;
    d.renderer
        .frame
        .set(Some((frame, chrome.panel, chrome.edge)));
    Ok(())
}

pub(in crate::desktop::color_dialog) unsafe fn bitmap(d: &Data, chrome: &Chrome) -> Result<Bitmap> {
    let lay = d.layout;
    let b = body(lay);
    let h = lay.screen.bottom - lay.screen.top;
    let dib = Bitmap::new(D2D_SIZE_U {
        width: b.right as u32,
        height: h as u32,
    })?;
    let target = &d.renderer.target;
    target.BindDC(dib.dc(), &rect(0, 0, b.right, h))?;
    let s = lay.dpi as f32 / 96.0;
    render_frame::draw(target, || {
        target.Clear(Some(&D2D1_COLOR_F::default()));
        let brush = target.CreateSolidColorBrush(&d2d_color(chrome.edge, 1.0), None)?;
        for (inset, color) in [(0.0, chrome.edge), (s, chrome.panel)] {
            brush.SetColor(&d2d_color(color, 1.0));
            let radius = 8.0 * s - inset;
            target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: inset,
                        top: b.top as f32 + inset,
                        right: b.right as f32 - inset,
                        bottom: b.bottom as f32 - inset,
                    },
                    radiusX: radius,
                    radiusY: radius,
                },
                &brush,
            );
            let x = lay.pointer_x as f32;
            let y = if lay.above { b.bottom } else { b.top } as f32;
            let dir = if lay.above { 1.0 } else { -1.0 };
            let path = d.renderer.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            let base = y - dir * inset * 1.5;
            sink.BeginFigure(
                D2D_POINT_2F {
                    x: x - 5.0 * s,
                    y: base,
                },
                D2D1_FIGURE_BEGIN_FILLED,
            );
            sink.AddLine(D2D_POINT_2F {
                x,
                y: y + dir * (6.0 * s - 1.5 * inset),
            });
            sink.AddLine(D2D_POINT_2F {
                x: x + 5.0 * s,
                y: base,
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            target.FillGeometry(&path, &brush, None);
        }
        let r = interior(lay);
        let _clip = render_frame::Clip::push(
            target,
            &D2D_RECT_F {
                left: r.left as f32,
                top: r.top as f32,
                right: r.right as f32,
                bottom: r.bottom as f32,
            },
        );
        target.Clear(Some(&D2D1_COLOR_F::default()));
        Ok(())
    })?;
    Ok(dib)
}
