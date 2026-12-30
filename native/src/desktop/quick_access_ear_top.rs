//! Top handle: the chevron changes direction, but the count remains upright.
use super::*;

pub(super) unsafe fn draw(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    dw: &IDWriteFactory,
    brush: &ID2D1SolidColorBrush,
    size: SIZE,
    s: f32,
    expansion: Expansion,
    count: usize,
) {
    let center = size.cy as f32 * 0.5;
    if expansion == Expansion::Locked {
        icons::draw_lock(rt, factory, 22. * s, center, s, true, brush);
    } else {
        let dy = if expansion != Expansion::Folded {
            -1.6
        } else {
            1.6
        } * s;
        for x in [17., 27.] {
            rt.DrawLine(
                D2D_POINT_2F {
                    x: x * s,
                    y: center - dy,
                },
                D2D_POINT_2F {
                    x: 22. * s,
                    y: center + dy,
                },
                brush,
                1.5 * s,
                None,
            );
        }
    }
    // As on the side handles, a missing font must not abort the drawing pass.
    let Ok(fmt) = dw.CreateTextFormat(
        w!("Consolas"),
        None,
        DWRITE_FONT_WEIGHT_BOLD,
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        9. * s,
        w!(""),
    ) else {
        return;
    };
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let label = count.to_string().encode_utf16().collect::<Vec<_>>();
    rt.DrawText(
        &label,
        &fmt,
        &D2D_RECT_F {
            left: 32. * s,
            top: 0.,
            right: 52. * s,
            bottom: size.cy as f32,
        },
        brush,
        D2D1_DRAW_TEXT_OPTIONS_NONE,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}
