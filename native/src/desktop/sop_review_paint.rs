//! Dark-obsidian Direct2D painting for `Otter.Native.SopReviewWindow`.
use super::sop_review_icons::{draw_icon, ReviewAction};
use otter_core::sop_document::SopDocument;
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::GetClientRect},
    },
};

pub(super) const TOP_H: f32 = 48.0;
pub(super) const BOTTOM_H: f32 = 48.0;
pub(super) const LIST_W: f32 = 252.0;
pub(super) const ROW_H: f32 = 58.0;

pub(super) fn hex(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

pub(super) struct ReviewLayout {
    pub w: f32,
    pub h: f32,
    pub top_btns: [(ReviewAction, D2D_RECT_F); 5],
    pub export_btns: [(ReviewAction, D2D_RECT_F); 4],
}

impl ReviewLayout {
    pub(super) fn new(w: f32, h: f32) -> Self {
        let mut bx = w - 16.0;
        let mut top_btns = [(ReviewAction::ToggleCrop, D2D_RECT_F::default()); 5];
        for (i, act) in ReviewAction::TOP_BAR.into_iter().rev().enumerate() {
            bx -= 30.0;
            top_btns[4 - i] = (
                act,
                D2D_RECT_F {
                    left: bx,
                    top: 9.0,
                    right: bx + 28.0,
                    bottom: 37.0,
                },
            );
            bx -= 6.0;
        }
        let mut ex = 16.0;
        let mut export_btns = [(ReviewAction::ExportLongPng, D2D_RECT_F::default()); 4];
        let widths = [116.0, 146.0, 146.0, 128.0];
        for (i, (act, bw)) in ReviewAction::EXPORTS.into_iter().zip(widths).enumerate() {
            export_btns[i] = (
                act,
                D2D_RECT_F {
                    left: ex,
                    top: h - BOTTOM_H + 9.0,
                    right: ex + bw,
                    bottom: h - 9.0,
                },
            );
            ex += bw + 10.0;
        }
        Self {
            w,
            h,
            top_btns,
            export_btns,
        }
    }
}

pub(super) unsafe fn paint(
    hwnd: HWND,
    doc: &SopDocument,
    selected: usize,
    scroll: f32,
    preview: Option<&(u32, u32, Vec<u8>)>,
) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let dpi = GetDpiForWindow(hwnd).clamp(96, 384) as f32;
    let w = (rc.right - rc.left).max(1) as f32 * 96.0 / dpi;
    let h = (rc.bottom - rc.top).max(1) as f32 * 96.0 / dpi;
    let layout = ReviewLayout::new(w, h);

    if let Ok(factory) = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
    {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            ..Default::default()
        };
        if let Ok(rt) = factory.CreateDCRenderTarget(&props) {
            if rt.BindDC(hdc, &rc).is_ok() {
                let target: ID2D1RenderTarget = windows::core::Interface::cast(&rt).unwrap();
                let dw = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).ok();
                let fmt = dw.as_ref().and_then(|f| {
                    f.CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        12.0,
                        w!("en-US"),
                    )
                    .ok()
                });
                target.BeginDraw();
                target.Clear(Some(&hex(0x090C11, 1.0)));
                if let Ok(brush) = target.CreateSolidColorBrush(&hex(0x0E1218, 1.0), None) {
                    // Chrome bars and hairlines.
                    target.FillRectangle(
                        &D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: w,
                            bottom: TOP_H,
                        },
                        &brush,
                    );
                    target.FillRectangle(
                        &D2D_RECT_F {
                            left: 0.0,
                            top: h - BOTTOM_H,
                            right: w,
                            bottom: h,
                        },
                        &brush,
                    );
                    target.FillRectangle(
                        &D2D_RECT_F {
                            left: 0.0,
                            top: TOP_H,
                            right: LIST_W,
                            bottom: h - BOTTOM_H,
                        },
                        &brush,
                    );
                    brush.SetColor(&hex(0x24282E, 1.0));
                    target.DrawLine(
                        D2D_POINT_2F { x: 0.0, y: TOP_H },
                        D2D_POINT_2F { x: w, y: TOP_H },
                        &brush,
                        1.0,
                        None,
                    );
                    target.DrawLine(
                        D2D_POINT_2F {
                            x: 0.0,
                            y: h - BOTTOM_H,
                        },
                        D2D_POINT_2F {
                            x: w,
                            y: h - BOTTOM_H,
                        },
                        &brush,
                        1.0,
                        None,
                    );
                    target.DrawLine(
                        D2D_POINT_2F {
                            x: LIST_W,
                            y: TOP_H,
                        },
                        D2D_POINT_2F {
                            x: LIST_W,
                            y: h - BOTTOM_H,
                        },
                        &brush,
                        1.0,
                        None,
                    );

                    // Top bar pure vector icons.
                    for (act, r) in layout.top_btns {
                        brush.SetColor(&hex(0x161B24, 1.0));
                        target.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 6.0,
                                radiusY: 6.0,
                            },
                            &brush,
                        );
                        brush.SetColor(&hex(0x24282E, 1.0));
                        target.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 6.0,
                                radiusY: 6.0,
                            },
                            &brush,
                            1.0,
                            None,
                        );
                        draw_icon(
                            &target,
                            &brush,
                            act,
                            (r.left + r.right) * 0.5,
                            (r.top + r.bottom) * 0.5,
                            hex(0xF7F8EF, 1.0),
                        );
                    }

                    // Left pane step rows.
                    let list_clip = D2D_RECT_F {
                        left: 0.0,
                        top: TOP_H + 1.0,
                        right: LIST_W - 1.0,
                        bottom: h - BOTTOM_H - 1.0,
                    };
                    target.PushAxisAlignedClip(&list_clip, D2D1_ANTIALIAS_MODE_ALIASED);
                    for (idx, step) in doc.steps.iter().enumerate() {
                        let ry = TOP_H + 8.0 + idx as f32 * ROW_H - scroll;
                        if ry + ROW_H < TOP_H || ry > h - BOTTOM_H {
                            continue;
                        }
                        let row = D2D_RECT_F {
                            left: 8.0,
                            top: ry,
                            right: LIST_W - 8.0,
                            bottom: ry + ROW_H - 6.0,
                        };
                        let active = idx == selected;
                        brush.SetColor(&hex(if active { 0x1A212C } else { 0x11161F }, 1.0));
                        target.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: row,
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            &brush,
                        );
                        brush.SetColor(&hex(if active { 0xD9FF38 } else { 0x24282E }, 1.0));
                        target.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: row,
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            &brush,
                            1.0,
                            None,
                        );
                        brush.SetColor(&hex(0xD9FF38, 1.0));
                        target.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: row.left + 17.0,
                                    y: (row.top + row.bottom) * 0.5,
                                },
                                radiusX: 10.0,
                                radiusY: 10.0,
                            },
                            &brush,
                        );
                        if let Some(f) = &fmt {
                            let num = windows::core::HSTRING::from(format!("{}", idx + 1));
                            brush.SetColor(&hex(0x090C11, 1.0));
                            target.DrawText(
                                &num,
                                f,
                                &D2D_RECT_F {
                                    left: row.left + 11.0,
                                    top: (row.top + row.bottom) * 0.5 - 8.0,
                                    right: row.left + 29.0,
                                    bottom: (row.top + row.bottom) * 0.5 + 8.0,
                                },
                                &brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let title = windows::core::HSTRING::from(step.title.as_str());
                            brush.SetColor(&hex(0xF7F8EF, 1.0));
                            target.DrawText(
                                &title,
                                f,
                                &D2D_RECT_F {
                                    left: row.left + 34.0,
                                    top: row.top + 8.0,
                                    right: row.right - 34.0,
                                    bottom: row.bottom - 8.0,
                                },
                                &brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        draw_icon(
                            &target,
                            &brush,
                            ReviewAction::MoveUp,
                            row.right - 22.0,
                            row.top + 15.0,
                            hex(0x9CA3AF, 1.0),
                        );
                        draw_icon(
                            &target,
                            &brush,
                            ReviewAction::MoveDown,
                            row.right - 22.0,
                            row.bottom - 15.0,
                            hex(0x9CA3AF, 1.0),
                        );
                    }
                    target.PopAxisAlignedClip();

                    // Right pane preview canvas.
                    let px0 = LIST_W + 16.0;
                    let py0 = TOP_H + 16.0;
                    let pw = (w - LIST_W - 32.0).max(16.0);
                    let ph = (h - TOP_H - BOTTOM_H - 96.0).max(16.0);
                    let box_r = D2D_RECT_F {
                        left: px0,
                        top: py0,
                        right: px0 + pw,
                        bottom: py0 + ph,
                    };
                    brush.SetColor(&hex(0x0E1218, 1.0));
                    target.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: box_r,
                            radiusX: 8.0,
                            radiusY: 8.0,
                        },
                        &brush,
                    );
                    if let Some((iw, ih, bytes)) = preview {
                        let bprops = D2D1_BITMAP_PROPERTIES {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.0,
                            dpiY: 96.0,
                        };
                        if let Ok(bmp) = target.CreateBitmap(
                            D2D_SIZE_U {
                                width: *iw,
                                height: *ih,
                            },
                            Some(bytes.as_ptr() as *const _),
                            iw * 4,
                            &bprops,
                        ) {
                            let scale = ((pw - 16.0) / *iw as f32)
                                .min((ph - 16.0) / *ih as f32)
                                .min(1.0);
                            let dw = *iw as f32 * scale;
                            let dh = *ih as f32 * scale;
                            let dst = D2D_RECT_F {
                                left: px0 + (pw - dw) * 0.5,
                                top: py0 + (ph - dh) * 0.5,
                                right: px0 + (pw + dw) * 0.5,
                                bottom: py0 + (ph + dh) * 0.5,
                            };
                            target.DrawBitmap(
                                &bmp,
                                Some(&dst),
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                        }
                    }

                    // Bottom export buttons.
                    for (act, r) in layout.export_btns {
                        let primary = act == ReviewAction::ExportLongPng;
                        brush.SetColor(&hex(if primary { 0xD9FF38 } else { 0x161B24 }, 1.0));
                        target.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            &brush,
                        );
                        brush.SetColor(&hex(if primary { 0xD9FF38 } else { 0x24282E }, 1.0));
                        target.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: r,
                                radiusX: 7.0,
                                radiusY: 7.0,
                            },
                            &brush,
                            1.0,
                            None,
                        );
                        let fg = hex(if primary { 0x090C11 } else { 0xF7F8EF }, 1.0);
                        draw_icon(
                            &target,
                            &brush,
                            act,
                            r.left + 16.0,
                            (r.top + r.bottom) * 0.5,
                            fg,
                        );
                        if let Some(f) = &fmt {
                            let label =
                                windows::core::HSTRING::from(crate::ui_text::text(act.label_key()));
                            brush.SetColor(&fg);
                            target.DrawText(
                                &label,
                                f,
                                &D2D_RECT_F {
                                    left: r.left + 30.0,
                                    top: r.top + 6.0,
                                    right: r.right - 6.0,
                                    bottom: r.bottom - 6.0,
                                },
                                &brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }
                let _ = target.EndDraw(None, None);
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}
