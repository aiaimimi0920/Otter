//! Base-image-only clipping and source-subrectangle drawing; clip must not leak into borders/annotations.
use super::*;

/// Use exactly the current export raster and destination, not a retained original or HWND.
pub(in crate::desktop::export) fn mosaic<'a>(
    image: &'a Image,
    layout: Option<&Layout>,
    sampling: Sampling,
    mut crop: Option<Rect>,
) -> Option<crate::mosaic::pixelate::Source<'a>> {
    let bounds = |r: D2D_RECT_F| Rect {
        x: r.left.into(),
        y: r.top.into(),
        width: (r.right - r.left).into(),
        height: (r.bottom - r.top).into(),
    };
    let mapping = match layout.map_or(sampling, |l| l.sampling) {
        Sampling::Empty => return None,
        Sampling::Region(p) => Some(p),
        Sampling::Full => layout.map(|l| Projection {
            source: Rect {
                x: 0.,
                y: 0.,
                width: image.width.into(),
                height: image.height.into(),
            },
            target: bounds(l.base),
        }),
    };
    if let Some(l) = layout {
        if let Some(c) = l.base_clip {
            let r = bounds(c);
            let v = l.visible;
            let x = r.x.max(v.x);
            let y = r.y.max(v.y);
            crop = Some(Rect {
                x,
                y,
                width: (r.x + r.width).min(v.x + v.width) - x,
                height: (r.y + r.height).min(v.y + v.height) - y,
            });
        }
    }
    annotations::sampling::image(image, mapping, crop)
}

pub(in crate::desktop::export) fn draw(
    target: &ID2D1RenderTarget,
    bitmap: &ID2D1Bitmap,
    layout: Option<&Layout>,
    sampling: Sampling,
    opacity: f32,
) {
    let mut destination = layout.map(|layout| layout.base);
    let mut source = None;
    match layout.map_or(sampling, |layout| layout.sampling) {
        Sampling::Empty => return,
        Sampling::Region(projection) => {
            destination = Some(rect(projection.target));
            source = Some(rect(projection.source));
        }
        Sampling::Full => {}
    }
    let clip = layout.and_then(|layout| layout.base_clip);
    unsafe {
        if let Some(clip) = clip {
            target.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        target.DrawBitmap(
            bitmap,
            destination.as_ref().map(|r| r as *const _),
            opacity,
            layout.map_or(D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, |layout| {
                layout.interpolation
            }),
            source.as_ref().map(|r| r as *const _),
        );
        if clip.is_some() {
            target.PopAxisAlignedClip();
        }
    }
}
fn rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x as f32,
        top: r.y as f32,
        right: (r.x + r.width) as f32,
        bottom: (r.y + r.height) as f32,
    }
}
