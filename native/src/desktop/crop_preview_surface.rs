//! Bounded D2D lower-layer scene thumbnail for strip preview (re-exports monotonic `Dib` from `otter-desktop-kit`).
use super::super::{
    annotations, canvas::Canvas, effect_cache, image::Image, render_frame, Apartment,
};
use crate::{
    pixels::{self, Pixels},
    viewport::{Point, Viewport},
};
use windows::core::{Error, Result};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

pub(in crate::desktop) use otter_desktop_kit::preview_dib::Dib;
pub(super) use otter_desktop_kit::preview_dib::MAX_PREVIEW_BYTES;

/// Build one bounded, protected lower-layer composition for the gesture, never a full-resolution export.
pub(in crate::desktop) unsafe fn thumbnail(canvas: &Canvas) -> Result<Image> {
    let invalid = || Error::new(E_FAIL, "Cannot prepare strip preview");
    let (view, (width, height), pixels) = super::thumbnail_layers(canvas).ok_or_else(invalid)?;
    let editor = canvas
        .editor
        .strip_preview_snapshot()
        .map_err(|_| invalid())?;
    let _apartment = Apartment::new()?;
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let bytes = pixels.len();
    let _gpu_lease = pixels::reserve(bytes * 2).ok_or_else(invalid)?;
    let output = wic.CreateBitmap(
        width,
        height,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapCacheOnLoad,
    )?;
    let format = D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
    };
    let target = canvas.factory.CreateWicBitmapRenderTarget(
        &output,
        &D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: format,
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        },
    )?;
    let bitmap = target.CreateBitmap(
        D2D_SIZE_U { width, height },
        Some(pixels.as_ptr().cast()),
        width * 4,
        &D2D1_BITMAP_PROPERTIES {
            pixelFormat: format,
            dpiX: 96.0,
            dpiY: 96.0,
        },
    )?;
    let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
    let mut lens = None;
    let vp = Viewport {
        origin: Point::default(),
        scale: 1.0,
    };
    render_frame::draw(&target, || {
        annotations::magnifier::scene(
            &mut lens,
            &target,
            editor.has_lens(),
            false,
            pixels::reserve,
            |t, pass| {
                t.Clear(Some(&D2D1_COLOR_F::default()));
                let _restore = render_frame::save_transform(t);
                let mut doc = Default::default();
                t.GetTransform(&mut doc);
                let original = doc;
                let (sx, sy) = (
                    width as f32 / view.frame.width as f32,
                    height as f32 / view.frame.height as f32,
                );
                (doc.M11, doc.M22, doc.M31, doc.M32) =
                    (sx, sy, -view.frame.x as f32 * sx, -view.frame.y as f32 * sy);
                t.SetTransform(&doc);
                let mut cache = effect_cache::Cache::default();
                annotations::draw_scene(
                    t,
                    &brush,
                    &editor,
                    vp,
                    Default::default(),
                    &mut cache,
                    pass,
                    Some(annotations::RasterScene {
                        source: annotations::sampling::layers(&canvas.editor),
                        opacity: 1.0,
                        allow_blur: true,
                        individual_planes: true,
                        sharp: &mut |_| {
                            let _restore = render_frame::save_transform(t);
                            t.SetTransform(&original);
                            t.DrawBitmap(
                                &bitmap,
                                None,
                                1.0,
                                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                None,
                            );
                            Ok(())
                        },
                        border: &mut || Ok(()),
                    }),
                )
            },
        )
    })?;
    let mut lease = pixels::reserve(bytes).ok_or_else(invalid)?;
    let mut data = Vec::new();
    data.try_reserve_exact(bytes).map_err(|_| invalid())?;
    if !lease.grow_to(data.capacity()) {
        return Err(invalid());
    }
    data.resize(bytes, 0);
    output.CopyPixels(std::ptr::null(), width * 4, &mut data)?;
    Ok(Image {
        width,
        height,
        pixels: Pixels::from_reserved(data, lease),
    })
}
