//! Draw the two committed images on one native pin, without changing editor layers.
use super::*;
use crate::desktop::{
    frame_style_draw::Frame,
    pin_image_wipe::{Axis, Divider},
    render_frame::Clip,
};

#[derive(Default)]
pub(super) struct Resources {
    frames: [Option<raster::Bitmap>; 2],
    brush: Option<ID2D1SolidColorBrush>,
}

impl Resources {
    unsafe fn sync(&mut self, target: &ID2D1RenderTarget, images: &[Image; 2]) -> Result<()> {
        for (frame, image) in self.frames.iter_mut().zip(images) {
            let size = (image.width, image.height);
            if !raster::matches(frame, Some(&image.pixels), size) {
                *frame = raster::upload(target, Some(&image.pixels), size)?;
            }
        }
        if self.brush.is_none() {
            self.brush = Some(target.CreateSolidColorBrush(&WHITE, None)?);
        }
        Ok(())
    }
}

const WHITE: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};
const DARK: D2D1_COLOR_F = D2D1_COLOR_F {
    r: 0.09,
    g: 0.09,
    b: 0.09,
    a: 1.0,
};

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

impl Canvas {
    #[cfg(test)]
    pub(in crate::desktop) fn read_wipe_for_test(
        &self,
    ) -> crate::desktop::presentation_readback_test::Pixels {
        let target = self.target.as_ref().unwrap();
        assert!(target.image_wipe.frames.iter().all(Option::is_some));
        target.surface.readback_for_test()
    }

    pub(super) unsafe fn draw_image_wipe(
        &mut self,
        size: D2D_SIZE_U,
        dpi: u32,
        images: &[Image; 2],
        divider: Divider,
    ) -> Result<()> {
        let resources = self.target.as_mut().expect("paint owns target creation");
        resources.surface.resize(size)?;
        let target = resources.surface.resource_target();
        resources.image_wipe.sync(target, images)?;
        target.SetDpi(dpi as f32, dpi as f32);
        let dip = 96.0 / dpi as f32;
        let (width, height) = (size.width as f32 * dip, size.height as f32 * dip);
        let max_width = images[0].width.max(images[1].width) as f32;
        let max_height = images[0].height.max(images[1].height) as f32;
        // Fit a common image plane, top-left aligned, without distorting unequal inputs.
        let scale = (width / max_width).min(height / max_height);
        let (x, y) = (
            (width - max_width * scale) / 2.0,
            (height - max_height * scale) / 2.0,
        );
        let length = divider.axis.along(width, height);
        let cross = divider.axis.along(height, width);
        let split = length * divider.ratio;
        let frame = Frame::new(self.frame_style, size, dpi);
        let wipe = &resources.image_wipe;
        let brush = wipe.brush.as_ref().expect("synced wipe brush");
        resources.surface.draw(|target| {
            target.Clear(Some(&D2D1_COLOR_F::default()));
            let _rounded = frame.clip(target, &self.factory)?;
            brush.SetColor(&DARK);
            target.FillRectangle(&rect(0.0, 0.0, width, height), brush);
            for ((start, end), (texture, image)) in [(0.0, split), (split, length)]
                .into_iter()
                .zip(wipe.frames.iter().zip(images))
            {
                if start < end {
                    let _clip =
                        Clip::push(target, &axis_rect(divider.axis, start, 0.0, end, cross));
                    target.DrawBitmap(
                        &texture.as_ref().expect("synced wipe image").bitmap,
                        Some(&rect(
                            x,
                            y,
                            x + image.width as f32 * scale,
                            y + image.height as f32 * scale,
                        )),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
            }
            for guide in divider.guides(width, height) {
                draw_divider(target, brush, guide.axis, guide.position, guide.cross);
            }
            frame.border(target)?;
            if self.show_lock_marks {
                crate::desktop::group_lock::pin::marks(target, &resources.brush);
            }
            Ok(())
        })?;
        self.paints = self.paints.saturating_add(1);
        Ok(())
    }
}

unsafe fn draw_divider(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    axis: Axis,
    position: f32,
    cross: f32,
) {
    let mid = cross / 2.0;
    let band =
        |left, top, right, bottom| axis_rect(axis, position + left, top, position + right, bottom);
    brush.SetColor(&DARK);
    target.FillRectangle(&band(-2.0, 0.0, 2.0, cross), brush);
    target.FillRectangle(&band(-7.0, mid - 12.0, 7.0, mid + 12.0), brush);
    brush.SetColor(&WHITE);
    target.FillRectangle(&band(-0.75, 0.0, 0.75, cross), brush);
    for offset in [-3.0, 3.0] {
        target.FillRectangle(
            &band(offset - 0.75, mid - 5.0, offset + 0.75, mid + 5.0),
            brush,
        );
    }
}

fn axis_rect(axis: Axis, start: f32, near: f32, end: f32, far: f32) -> D2D_RECT_F {
    match axis {
        Axis::X => rect(start, near, end, far),
        Axis::Y => rect(near, start, far, end),
    }
}
