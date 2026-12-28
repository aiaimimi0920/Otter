//! Per-pixel layered countdown face rendered through D2D.
use super::*;

fn rgba(hex: u32, a: f32) -> D2D1_COLOR_F {
    let ch = |s: u32| ((hex >> s) & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F {
        r: ch(16),
        g: ch(8),
        b: ch(0),
        a,
    }
}

unsafe fn create_canvas(side: i32) -> Result<(ID2D1DCRenderTarget, Bitmap, IDWriteTextFormat)> {
    let sz = side as u32;
    let bitmap = Bitmap::new(D2D_SIZE_U {
        width: sz,
        height: sz,
    })?;
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
    let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    })?;
    target.BindDC(
        bitmap.dc(),
        &RECT {
            right: side,
            bottom: side,
            ..Default::default()
        },
    )?;
    target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    let dw = crate::desktop::annotation_text::shared_factory()?;
    let font = dw.CreateTextFormat(
        w!("Microsoft YaHei UI"),
        None,
        DWRITE_FONT_WEIGHT_BOLD,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        side as f32 * 0.42,
        w!(""),
    )?;
    font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
    font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    Ok((target, bitmap, font))
}

pub(super) unsafe fn paint(hwnd: HWND, st: &State) -> Result<()> {
    let elapsed = (st.started.elapsed().as_millis() as u64).min(TOTAL_MS);
    let rem_ms = TOTAL_MS - elapsed;
    let digit = rem_ms.div_ceil(1000).clamp(1, 3);
    let progress = rem_ms as f32 / TOTAL_MS as f32;
    // Failed drawing/submission invalidates the cache; never keep a failed target.
    // Release the RefCell borrow before UpdateLayeredWindow can deliver messages.
    let canvas = match st.canvas.take() {
        Some(canvas) => canvas,
        None => create_canvas(st.side)?,
    };
    let (target, bitmap, font) = &canvas;
    let dw = crate::desktop::annotation_text::shared_factory()?;
    let units: Vec<u16> = digit.to_string().encode_utf16().collect();
    let layout = dw.CreateTextLayout(&units, font, st.side as f32, st.side as f32)?;
    let colors = crate::desktop::strip_theme::current().colors();
    let brush = target.CreateSolidColorBrush(&rgba(colors.panel, 0.96), None)?;
    let c = D2D_POINT_2F {
        x: st.side as f32 * 0.5,
        y: st.side as f32 * 0.5,
    };
    let (disc_r, arc_r) = (st.side as f32 * 0.44, st.side as f32 * 0.37);
    let stroke_w = (st.side as f32 * 0.045).max(3.0);
    crate::desktop::render_frame::draw(target, || {
        target.Clear(Some(&D2D1_COLOR_F::default()));
        let ell = D2D1_ELLIPSE {
            point: c,
            radiusX: disc_r,
            radiusY: disc_r,
        };
        target.FillEllipse(&ell, &brush);
        brush.SetColor(&rgba(colors.edge, 0.94));
        target.DrawEllipse(&ell, &brush, 1.5, None);
        let track = D2D1_ELLIPSE {
            point: c,
            radiusX: arc_r,
            radiusY: arc_r,
        };
        brush.SetColor(&rgba(colors.line, 0.95));
        target.DrawEllipse(&track, &brush, stroke_w, None);
        let mut prev = None;
        brush.SetColor(&rgba(colors.accent, 1.0));
        for i in 0..=64 {
            let frac = i as f32 / 64.0;
            if frac > progress + 1e-4 {
                break;
            }
            let ang = -std::f32::consts::FRAC_PI_2 + frac * std::f32::consts::TAU;
            let pt = D2D_POINT_2F {
                x: c.x + arc_r * ang.cos(),
                y: c.y + arc_r * ang.sin(),
            };
            if let Some(p0) = prev {
                target.DrawLine(p0, pt, &brush, stroke_w, None);
            }
            prev = Some(pt);
        }
        brush.SetColor(&rgba(colors.text, 1.0));
        target.DrawTextLayout(
            D2D_POINT_2F::default(),
            &layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        Ok(())
    })?;
    GdiFlush().ok()?;
    let sz = SIZE {
        cx: st.side,
        cy: st.side,
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    UpdateLayeredWindow(
        hwnd,
        None,
        Some(&st.pos),
        Some(&sz),
        Some(bitmap.dc()),
        Some(&POINT::default()),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    )?;
    *st.canvas.borrow_mut() = Some(canvas);
    Ok(())
}

#[cfg(test)]
#[test]
fn countdown_discards_failed_target_and_recreates_on_next_frame() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let overlay = CountdownOverlay::spawn(
            HWND::default(),
            RECT {
                left: 100,
                top: 100,
                right: 500,
                bottom: 400,
            },
        )
        .unwrap();
        let state = &*overlay.raw;
        // A second BeginDraw places a real D2D target in an error state.
        state.canvas.borrow().as_ref().unwrap().0.BeginDraw();
        assert!(paint(overlay.hwnd(), state).is_err());
        assert!(state.canvas.borrow().is_none());
        paint(overlay.hwnd(), state).unwrap();
        assert!(state.canvas.borrow().is_some());
        use neuro_mini_ui::theme::{Graphite, Preference};
        for (mode, theme) in [
            (Preference::Light, Graphite::Light),
            (Preference::Dark, Graphite::Dark),
        ] {
            crate::desktop::strip_theme::publish(mode);
            paint(overlay.hwnd(), state).unwrap();
            let pixels = state.canvas.borrow().as_ref().unwrap().1.pixels();
            assert_eq!(pixels[0], [0; 4]);
            let [_, r, g, b] = theme.colors().text.to_be_bytes();
            assert!(
                pixels.contains(&[b, g, r, 255]),
                "wrong face for countdown: {theme:?}"
            );
            if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                let suffix = if theme == Graphite::Light {
                    "light"
                } else {
                    "dark"
                };
                let rgb: Vec<_> = pixels
                    .iter()
                    .flat_map(|&[b, g, r, a]| {
                        // Display the premultiplied layered window against the matching desktop surface.
                        let [_, br, bg, bb] = theme.colors().background.to_be_bytes();
                        let compose = |v: u8, under: u8| {
                            v.saturating_add(((255 - u16::from(a)) * u16::from(under) / 255) as u8)
                        };
                        [compose(r, br), compose(g, bg), compose(b, bb)]
                    })
                    .collect();
                let size = RECT {
                    right: state.side,
                    bottom: state.side,
                    ..Default::default()
                };
                crate::desktop::modal_bitmap_fixture::save(
                    &dir,
                    &format!("record-countdown-{suffix}"),
                    theme.colors().text,
                    size,
                    &rgb,
                );
            }
        }
    });
}
