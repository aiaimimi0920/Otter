//! Real software Direct2D output and COM texture identity; no physical desktop or clipboard.
use super::*;
use crate::desktop::{
    pin_anim_hud_paint::{self, Hud},
    pin_anim_replay::Session,
};
use windows::{
    core::Interface,
    Win32::{Graphics::Imaging::*, System::Com::*},
};

unsafe fn target(w: u32, h: u32, dpi: u32) -> (IWICBitmap, ID2D1RenderTarget) {
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
    let bitmap = wic
        .CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
        .unwrap();
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
    let target = factory
        .CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            },
        )
        .unwrap();
    (bitmap, target)
}

fn session() -> Session {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_animated(2, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for color in [[11, 22, 33, 255], [44, 55, 66, 255]] {
        writer.write_image_data(&color.repeat(2)).unwrap();
    }
    writer.finish().unwrap();
    let seq = otter_media::anim_sequence::Sequence::decode(
        bytes.into_boxed_slice().into_vec().into(),
        &|| false,
    )
    .unwrap()
    .unwrap();
    Session::new(seq)
}

#[test]
fn animated_pin_d2d_hud_is_clean_without_hover_and_bounded_at_three_dpis() {
    let _apartment = crate::desktop::Apartment::new().unwrap();
    unsafe {
        let mut session = session();
        session.badge = std::time::Instant::now();
        let source = session.last.pixels.clone();
        for dpi in [96u32, 144, 192] {
            for width in [24u32, 100, 180, 320] {
                let (w, h) = (width * dpi / 96, 80 * dpi / 96);
                let (bitmap, target) = target(w, h, dpi);
                let brush = target
                    .CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)
                    .unwrap();
                for (hover, paused) in [(false, false), (true, false), (false, true)] {
                    session.hover = hover;
                    session.control.playing = !paused;
                    let hud = Hud::from_session(&session);
                    target.BeginDraw();
                    target.Clear(Some(&D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 1.0,
                        a: 1.0,
                    }));
                    pin_anim_hud_paint::paint(&hud, &target, &brush).unwrap();
                    target.EndDraw(None, None).unwrap();
                    let mut pixels = vec![0; (w * h * 4) as usize];
                    bitmap
                        .CopyPixels(std::ptr::null(), w * 4, &mut pixels)
                        .unwrap();
                    let changed = pixels
                        .chunks_exact(4)
                        .filter(|p| *p != [255, 0, 0, 255])
                        .count();
                    assert_eq!(
                        changed > 0,
                        hover || paused,
                        "{dpi}/{width}/{hover}/{paused}"
                    );
                    assert_eq!(
                        &*source, &*session.last.pixels,
                        "presentation never mutates frame pixels"
                    );
                    assert!(pixels.chunks_exact(4).all(|p| p[3] == 255));
                }
            }
        }
    }
}

#[test]
fn animated_pin_texture_fast_upload_is_opt_in_and_static_replacement_remains_transactional() {
    let _apartment = crate::desktop::Apartment::new().unwrap();
    unsafe {
        let (bitmap, target) = target(2, 1, 96);
        let session = session();
        let first = Image {
            width: 2,
            height: 1,
            pixels: session.last.pixels.clone(),
        };
        let second = Image {
            width: 2,
            height: 1,
            pixels: session.sequence.frame(1).unwrap().pixels,
        };
        let mut editor = super::super::editor(Some(&first)).unwrap();
        let mut resources = Resources::default();
        resources
            .sync_animation(&target, Some(&first), &editor, true)
            .unwrap();
        let original = resources.base.as_ref().unwrap().bitmap.clone();
        assert!(editor.replace_source(second.pixels.clone()));
        resources
            .sync_animation(&target, Some(&second), &editor, true)
            .unwrap();
        assert_eq!(
            original.as_raw(),
            resources.base.as_ref().unwrap().bitmap.as_raw()
        );
        target.BeginDraw();
        target.Clear(Some(&D2D1_COLOR_F::default()));
        target.DrawBitmap(
            &original,
            None,
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
        );
        target.EndDraw(None, None).unwrap();
        let mut bytes = [0; 8];
        bitmap.CopyPixels(std::ptr::null(), 8, &mut bytes).unwrap();
        assert_eq!(&bytes, &*second.pixels);
        assert!(editor.replace_source(first.pixels.clone()));
        resources
            .sync_animation(&target, Some(&first), &editor, false)
            .unwrap();
        let static_texture = resources.base.as_ref().unwrap().bitmap.clone();
        assert_ne!(original.as_raw(), static_texture.as_raw());
        let invalid = Image {
            width: 2,
            height: 1,
            pixels: vec![0; 4].into(),
        };
        assert!(resources
            .sync_animation(&target, Some(&invalid), &editor, false)
            .is_err());
        assert_eq!(
            static_texture.as_raw(),
            resources.base.as_ref().unwrap().bitmap.as_raw()
        );
        assert!(resources
            .base
            .as_ref()
            .unwrap()
            .pixels
            .same_storage(&first.pixels));
    }
}
