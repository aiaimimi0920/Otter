//! Draw directly into the same physical pixel target sampled by the magnifier.
//! Integer spans and an opaque brush prevent antialiasing from mixing hidden ink.
use crate::{
    editor::Stroke,
    stroke_style::Color,
    viewport::{Point, Viewport},
};
use otter_core::solid_redact::{spans, Mask};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{E_INVALIDARG, E_OUTOFMEMORY},
        Graphics::Direct2D::{Common::*, *},
    },
};

pub(super) unsafe fn draw(
    target: &ID2D1RenderTarget,
    stroke: &Stroke,
    viewport: Viewport,
    Color(r, g, b): Color,
) -> Result<()> {
    let bad = || Error::new(E_INVALIDARG, "Invalid solid redaction geometry");
    let mut orig = Default::default();
    target.GetTransform(&mut orig);
    let (mut dpi_x, mut dpi_y) = (0., 0.);
    target.GetDpi(&mut dpi_x, &mut dpi_y);
    let (sx, sy) = (dpi_x / 96., dpi_y / 96.);
    if !(sx > 0. && sy > 0. && sx.is_finite() && sy.is_finite()) {
        return Err(bad());
    }
    let convert = |p: Point| {
        let x = viewport.origin.x + p.x * viewport.scale;
        let y = viewport.origin.y + p.y * viewport.scale;
        Point {
            x: (x * orig.M11 + y * orig.M21 + orig.M31) * sx,
            y: (x * orig.M12 + y * orig.M22 + orig.M32) * sy,
        }
    };
    let mut points = Vec::new();
    points
        .try_reserve_exact(stroke.points.len())
        .map_err(|_| Error::from_hresult(E_OUTOFMEMORY))?;
    points.extend(stroke.points.iter().copied().map(convert));
    let mask = if stroke.effect_rect {
        let q: [Point; 4] = points.as_slice().try_into().map_err(|_| bad())?;
        // An unextended rectangular draft has no area yet.
        if stroke.points[0] == stroke.points[1] || stroke.points[1] == stroke.points[2] {
            return Ok(());
        }
        Mask::Quad(q)
    } else {
        // Largest singular value conservatively covers a circular brush under
        // non-uniform export scaling, including a rotated or mirrored frame.
        let (a, b, c, d) = (orig.M11 * sx, orig.M12 * sy, orig.M21 * sx, orig.M22 * sy);
        let scale = ((a + d).hypot(b - c) + (a - d).hypot(b + c)) * 0.5;
        Mask::Brush {
            points: &points,
            width: stroke.width * viewport.scale * scale,
        }
    };
    let brush = target.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: r as f32 / 255.,
            g: g as f32 / 255.,
            b: b as f32 / 255.,
            a: 1.,
        },
        None,
    )?;
    let aa = target.GetAntialiasMode();
    let mut device = orig;
    device.M11 = 1. / sx;
    device.M22 = 1. / sy;
    device.M12 = 0.;
    device.M21 = 0.;
    device.M31 = 0.;
    device.M32 = 0.;
    let size = target.GetPixelSize();
    target.SetTransform(&device);
    target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
    let fill = |top: u32, bottom: u32, left: u32, right: u32| {
        target.FillRectangle(
            &D2D_RECT_F {
                left: left as f32,
                top: top as f32,
                right: right as f32,
                bottom: bottom as f32,
            },
            &brush,
        );
    };
    // Large aligned rectangles become a single device draw. Only combine
    // consecutive identical spans, never bridge gaps between brush segments.
    let mut pending = None;
    let result = spans((size.width, size.height), mask, |y, left, right| {
        if let Some((_, bottom, l, r)) = pending.as_mut() {
            if *bottom == y && *l == left && *r == right {
                *bottom = y + 1;
                return;
            }
        }
        if let Some((top, bottom, l, r)) = pending.replace((y, y + 1, left, right)) {
            fill(top, bottom, l, r);
        }
    });
    if let Some((top, bottom, l, r)) = pending {
        fill(top, bottom, l, r);
    }
    target.SetAntialiasMode(aa);
    target.SetTransform(&orig);
    result.map_err(|_| bad())
}
