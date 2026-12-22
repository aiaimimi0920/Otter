//! Shared Direct2D glyphs for studio transport, edits, zoom and track headers.
use super::*;
use crate::desktop::modal_shell::aa;
use windows::Win32::{
    Graphics::{
        Direct2D::{Common::*, *},
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    UI::Controls::{
        DRAWITEMSTRUCT, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX,
        TTTOOLINFOW,
    },
};

pub(in crate::desktop::record_entry::export_dialog) unsafe fn draw_icon_button(
    h: HWND,
    item: &DRAWITEMSTRUCT,
    id: u16,
    state: &State,
) -> bool {
    let label = matches!(id, 38 | 92);
    if !matches!(
        id,
        38 | 92
            | ID_PLAY
            | layout::ID_REWIND
            | layout::ID_SEG_CUT
            | layout::ID_SEG_DELETE_SPEED
            | layout::ID_SEG_AUTO_IDLE
            | layout::ID_SEG_CLEAR_SPEED
            | ID_ZOOM_AUTO
            | ID_ZOOM_RIGHT
            | ID_ZOOM_CLEAR
            | ID_ZOOM_DELETE
    ) {
        return false;
    }
    let disabled = item.itemState.0 & 0x0004 != 0;
    let hot = !disabled
        && (item.itemState.0 & 0x11 != 0
            || !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid());
    let accent = modal_shell::accent();
    let cut = id == layout::ID_SEG_CUT
        && state.selected_seg.get().is_some_and(|i| {
            state
                .plan
                .borrow()
                .segments()
                .get(i)
                .is_some_and(|seg| seg.op == otter_core::record_timeline_edits::SegmentOp::Cut)
        });
    let (fill, border, fg) = if label {
        (
            modal_shell::BG_CARD,
            modal_shell::BG_CARD,
            if id == 38 { 0x94A3B8 } else { accent },
        )
    } else if disabled {
        (0x14181F, 0x24282E, 0x565D63)
    } else if id == ID_PLAY {
        (if hot { 0xE7FF84 } else { accent }, accent, 0x090C11)
    } else if cut {
        (0x351B23, 0xFB7185, 0xFDA4AF)
    } else if hot {
        (0x28311F, accent, accent)
    } else {
        (0x111720, 0x2A313B, 0xD2DAE4)
    };
    aa::fill(item.hDC, item.rcItem, modal_shell::BG_CARD);
    let face = aa::inset(item.rcItem, 1);
    if !label {
        aa::rounded(item.hDC, face, modal_shell::px(h, 6), fill, border);
    }
    draw_glyph(
        item.hDC,
        aa::inset(face, modal_shell::px(h, 3)),
        id,
        fg,
        fill,
        state.playing.get(),
    );
    true
}

unsafe fn draw_glyph(dc: HDC, rc: RECT, id: u16, rgb: u32, bg: u32, playing: bool) {
    let (bw, bh) = (rc.right - rc.left, rc.bottom - rc.top);
    if bw <= 4 || bh <= 4 {
        return;
    }
    let Ok(factory) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
    else {
        return;
    };
    let mut props = D2D1_RENDER_TARGET_PROPERTIES::default();
    props.r#type = D2D1_RENDER_TARGET_TYPE_SOFTWARE;
    props.dpiX = 96.;
    props.dpiY = 96.;
    props.pixelFormat.format = DXGI_FORMAT_B8G8R8A8_UNORM;
    props.pixelFormat.alphaMode = D2D1_ALPHA_MODE_IGNORE;
    let Ok(target) = factory.CreateDCRenderTarget(&props) else {
        return;
    };
    if target.BindDC(dc, &rc).is_err() {
        return;
    }
    let col = |c: u32| D2D1_COLOR_F {
        r: ((c >> 16) & 0xFF) as f32 / 255.0,
        g: ((c >> 8) & 0xFF) as f32 / 255.0,
        b: (c & 0xFF) as f32 / 255.0,
        a: 1.0,
    };
    let Ok(brush) = target.CreateSolidColorBrush(&col(rgb), None) else {
        return;
    };
    let mut sp = D2D1_STROKE_STYLE_PROPERTIES::default();
    sp.startCap = D2D1_CAP_STYLE_ROUND;
    sp.endCap = D2D1_CAP_STYLE_ROUND;
    sp.lineJoin = D2D1_LINE_JOIN_ROUND;
    let Ok(stroke) = factory.CreateStrokeStyle(&sp, None) else {
        return;
    };
    let s = (bw.min(bh) as f32 * 0.74) / 16.0;
    let (ox, oy) = ((bw as f32 - 16.0 * s) * 0.5, (bh as f32 - 16.0 * s) * 0.5);
    let sw = (1.35 * s).max(1.1);
    let pt = |x: f32, y: f32| D2D_POINT_2F {
        x: ox + x * s,
        y: oy + y * s,
    };
    let line = |x1: f32, y1: f32, x2: f32, y2: f32| {
        target.DrawLine(pt(x1, y1), pt(x2, y2), &brush, sw, &stroke)
    };
    let ring = |x, y, r: f32| {
        target.DrawEllipse(
            &D2D1_ELLIPSE {
                point: pt(x, y),
                radiusX: r * s,
                radiusY: r * s,
            },
            &brush,
            sw,
            &stroke,
        )
    };
    target.BeginDraw();
    target.Clear(Some(&col(bg)));
    match id {
        ID_PLAY if playing => {
            for x in [5.5, 10.5] {
                target.DrawLine(pt(x, 3.5), pt(x, 12.5), &brush, 2.6 * s, None);
            }
        }
        ID_PLAY => {
            if let Ok(path) = factory.CreatePathGeometry() {
                if let Ok(sink) = path.Open() {
                    sink.BeginFigure(pt(5., 2.5), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(pt(13., 8.));
                    sink.AddLine(pt(5., 13.5));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    if sink.Close().is_ok() {
                        target.FillGeometry(&path, &brush, None);
                    }
                }
            }
        }
        layout::ID_SEG_CUT | 38 => {
            ring(4., 4., 2.);
            ring(4., 12., 2.);
            line(5.5, 5.4, 14., 12.7);
            line(5.5, 10.6, 14., 3.3);
        }
        ID_ZOOM_RIGHT => {
            let mouse = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: pt(2., 2.).x,
                    top: pt(2., 2.).y,
                    right: pt(11., 14.).x,
                    bottom: pt(11., 14.).y,
                },
                radiusX: 4. * s,
                radiusY: 4. * s,
            };
            target.DrawRoundedRectangle(&mouse, &brush, sw, &stroke);
            line(6.5, 2., 6.5, 7.);
            line(2., 7., 11., 7.);
            line(8.6, 4., 8.6, 5.);
            line(12.5, 3., 14., 1.5);
            line(13., 6., 15., 6.);
        }
        layout::ID_SEG_AUTO_IDLE => {
            for x in [2., 7.] {
                line(x, 5., x + 4., 9.);
                line(x + 4., 9., x, 13.);
            }
            line(12.5, 1.5, 12.5, 5.5);
            line(10.5, 3.5, 14.5, 3.5);
        }
        layout::ID_SEG_CLEAR_SPEED => {
            line(2., 3., 13., 3.);
            line(2., 7.5, 8., 7.5);
            line(2., 12., 6., 12.);
            line(10., 9., 14., 13.);
            line(14., 9., 10., 13.);
        }
        layout::ID_REWIND => {
            line(3., 3., 3., 13.);
            line(5.5, 8., 12.5, 3.);
            line(12.5, 3., 12.5, 13.);
            line(12.5, 13., 5.5, 8.);
        }
        layout::ID_SEG_DELETE_SPEED | ID_ZOOM_DELETE => {
            line(2.5, 4., 13.5, 4.);
            line(6.5, 2., 9.5, 2.);
            line(4., 4., 5., 14.);
            line(5., 14., 11., 14.);
            line(11., 14., 12., 4.);
            line(8., 7., 8., 11.);
        }
        92 | ID_ZOOM_CLEAR => {
            ring(6.5, 6.5, 5.);
            line(10.1, 10.1, 14.5, 14.5);
            if id == ID_ZOOM_CLEAR {
                line(4.8, 4.8, 8.2, 8.2);
                line(4.8, 8.2, 8.2, 4.8);
            } else {
                line(6.5, 4.3, 6.5, 8.7);
                line(4.3, 6.5, 8.7, 6.5);
            }
        }
        ID_ZOOM_AUTO => {
            line(3., 13., 10., 6.);
            line(11., 2., 11., 4.);
            line(13., 5., 15., 5.);
            line(6., 3., 7., 4.);
            line(12., 9., 13., 10.);
        }
        _ => debug_assert!(false, "missing studio icon {id}"),
    }
    let _ = target.EndDraw(None, None);
}

pub(in crate::desktop::record_entry::export_dialog::zoom_ui) unsafe fn bind_tooltips(h: HWND) {
    let Ok(tip) = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        w!("tooltips_class32"),
        None,
        WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
        0,
        0,
        0,
        0,
        Some(h),
        None,
        None,
        None,
    ) else {
        return;
    };
    for (cid, key) in [
        (ID_PLAY, "record-preview-toggle"),
        (layout::ID_REWIND, "record-rewind"),
        (layout::ID_SEG_CUT, "record-seg-cut"),
        (layout::ID_SEG_AUTO_IDLE, "record-seg-auto-idle"),
        (layout::ID_SEG_DELETE_SPEED, "record-seg-delete-speed"),
        (layout::ID_SEG_CLEAR_SPEED, "record-seg-clear-speed"),
        (ID_ZOOM_DELETE, "record-zoom-delete"),
        (ID_ZOOM_AUTO, "record-zoom-auto"),
        (ID_ZOOM_RIGHT, "record-zoom-right"),
        (ID_ZOOM_CLEAR, "record-zoom-clear"),
    ] {
        if let Ok(ctl) = GetDlgItem(Some(h), i32::from(cid)) {
            let mut wide: Vec<u16> = ui_text::text(key).encode_utf16().chain([0]).collect();
            let info = TTTOOLINFOW {
                cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                uFlags: TTF_IDISHWND | TTF_SUBCLASS,
                hwnd: h,
                uId: ctl.0 as usize,
                lpszText: windows::core::PWSTR(wide.as_mut_ptr()),
                ..Default::default()
            };
            SendMessageW(
                tip,
                TTM_ADDTOOLW,
                Some(WPARAM(0)),
                Some(LPARAM(&info as *const _ as isize)),
            );
        }
    }
}
