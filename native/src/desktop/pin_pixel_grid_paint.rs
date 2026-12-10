//! Physical-pixel geometry shared by presentation and explicit scaled output.
use otter_core::pin_pixel_view::{visible_grid_lines, PixelViewConfig};
use windows::{
    core::Result,
    Win32::Graphics::Direct2D::{Common::*, *},
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Geometry {
    pub origin: (f32, f32),
    pub step: (f32, f32),
    pub source: (u32, u32),
    pub bounds: D2D_RECT_F,
}
impl Geometry {
    /// D2D destinations are DIPs *after* the document transform; textures are pixels.
    pub unsafe fn new(
        target: &ID2D1RenderTarget,
        destination: D2D_RECT_F,
        source: D2D_RECT_F,
        size: (u32, u32),
    ) -> Self {
        let mut matrix = Default::default();
        target.GetTransform(&mut matrix);
        let (mut dx, mut dy) = (0.0, 0.0);
        target.GetDpi(&mut dx, &mut dy);
        let point = |x: f32, y: f32| {
            (
                (x * matrix.M11 + y * matrix.M21 + matrix.M31) * dx / 96.0,
                (x * matrix.M12 + y * matrix.M22 + matrix.M32) * dy / 96.0,
            )
        };
        let a = point(destination.left, destination.top);
        let b = point(destination.right, destination.top);
        let c = point(destination.left, destination.bottom);
        // Admitted source slices are positive but may cover less than one pixel.
        // Clamping them to one changes both physical density and inverse hit mapping.
        let step = (
            (b.0 - a.0).hypot(b.1 - a.1) / (source.right - source.left),
            (c.0 - a.0).hypot(c.1 - a.1) / (source.bottom - source.top),
        );
        Self {
            origin: (a.0 - source.left * step.0, a.1 - source.top * step.1),
            step,
            source: size,
            bounds: D2D_RECT_F {
                left: a.0,
                top: a.1,
                right: b.0,
                bottom: c.1,
            },
        }
    }
    pub fn hit(self, point: (f32, f32)) -> Option<(u32, u32)> {
        if point.0 < self.bounds.left
            || point.0 >= self.bounds.right
            || point.1 < self.bounds.top
            || point.1 >= self.bounds.bottom
        {
            return None;
        }
        otter_core::pin_pixel_view::source_pixel(point, self.origin, self.step, self.source)
    }
    pub fn cell(self, pixel: (u32, u32)) -> D2D_RECT_F {
        let left = self.origin.0 + pixel.0 as f32 * self.step.0;
        let top = self.origin.1 + pixel.1 as f32 * self.step.1;
        D2D_RECT_F {
            left,
            top,
            right: left + self.step.0,
            bottom: top + self.step.1,
        }
    }
}

pub(super) unsafe fn draw_grid(
    target: &ID2D1RenderTarget,
    geometry: Geometry,
    view: PixelViewConfig,
) -> Result<()> {
    let alpha = view.grid_opacity(geometry.step.0);
    if alpha == 0.0 {
        return Ok(());
    }
    let size = target.GetPixelSize();
    let r = geometry.bounds;
    let clip = D2D_RECT_F {
        left: r.left.max(0.0),
        top: r.top.max(0.0),
        right: r.right.min(size.width as f32),
        bottom: r.bottom.min(size.height as f32),
    };
    if clip.right <= clip.left || clip.bottom <= clip.top {
        return Ok(());
    }
    let brush = target.CreateSolidColorBrush(
        &D2D1_COLOR_F {
            r: 148.0 / 255.0,
            g: 163.0 / 255.0,
            b: 184.0 / 255.0,
            a: alpha,
        },
        None,
    )?;
    let mut matrix = Default::default();
    target.GetTransform(&mut matrix);
    let (mut dx, mut dy) = (0.0, 0.0);
    target.GetDpi(&mut dx, &mut dy);
    let aa = target.GetAntialiasMode();
    let mut identity = matrix;
    identity.M11 = 1.0;
    identity.M22 = 1.0;
    identity.M12 = 0.0;
    identity.M21 = 0.0;
    identity.M31 = 0.0;
    identity.M32 = 0.0;
    target.SetTransform(&identity);
    target.SetDpi(96.0, 96.0);
    target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
    // Clip ownership stays with the caller; no grid coordinates leave the source slice.
    for x in visible_grid_lines(
        geometry.origin.0,
        geometry.step.0,
        geometry.source.0,
        (clip.left, clip.right),
    ) {
        target.DrawLine(
            D2D_POINT_2F { x, y: clip.top },
            D2D_POINT_2F { x, y: clip.bottom },
            &brush,
            1.0,
            None,
        );
    }
    for y in visible_grid_lines(
        geometry.origin.1,
        geometry.step.1,
        geometry.source.1,
        (clip.top, clip.bottom),
    ) {
        target.DrawLine(
            D2D_POINT_2F { x: clip.left, y },
            D2D_POINT_2F { x: clip.right, y },
            &brush,
            1.0,
            None,
        );
    }
    target.SetAntialiasMode(aa);
    target.SetDpi(dx, dy);
    target.SetTransform(&matrix);
    Ok(())
}
