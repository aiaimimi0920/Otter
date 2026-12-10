//! Real D2D sampling at physical density and grid state isolation, without a desktop HWND.
use super::*;
use windows::Win32::{Graphics::Imaging::*, System::Com::*};
fn render(crisp: bool, grid: bool, dpi: f32, width: u32) -> Vec<u8> {
    render_slice(crisp, grid, dpi, width, 4.0)
}
fn render_slice(crisp: bool, grid: bool, dpi: f32, width: u32, extent: f32) -> Vec<u8> {
    let _apt = crate::desktop::Apartment::new().unwrap();
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let output = wic
            .CreateBitmap(
                width,
                width,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )
            .unwrap();
        let factory: ID2D1Factory =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
        let target = factory
            .CreateWicBitmapRenderTarget(
                &output,
                &D2D1_RENDER_TARGET_PROPERTIES {
                    dpiX: dpi,
                    dpiY: dpi,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    ..Default::default()
                },
            )
            .unwrap();
        let image = Image {
            width: 4,
            height: 4,
            pixels: (0..16)
                .flat_map(|i| {
                    let v = if (i % 4 + i / 4) % 2 == 0 { 0 } else { 255 };
                    [v, v, v, 255]
                })
                .collect::<Vec<_>>()
                .into(),
        };
        let mut resources = Resources::default();
        resources.pixel_view = otter_core::pin_pixel_view::PixelViewConfig {
            crisp_upscale: crisp,
            show_grid: grid,
        };
        resources
            .sync_sized(&target, Some(&image), None, (0, 0))
            .unwrap();
        let rect = D2D_RECT_F {
            left: 0.,
            top: 0.,
            right: width as f32 * 96. / dpi,
            bottom: width as f32 * 96. / dpi,
        };
        let mut before = Default::default();
        target.GetTransform(&mut before);
        target.BeginDraw();
        target.Clear(Some(&D2D1_COLOR_F::default()));
        let mapping = (extent < 1.0).then_some(crate::image_projection::Projection {
            source: crate::crop_geometry::Rect {
                x: 0.75,
                y: 0.75,
                width: extent as f64,
                height: extent as f64,
            },
            target: crate::crop_geometry::Rect {
                x: 0.0,
                y: 0.0,
                width: rect.right as f64,
                height: rect.bottom as f64,
            },
        });
        // A mapped draw applies viewport origin; Default has a 20 DIP editor inset.
        let viewport = Viewport {
            origin: Point::default(),
            scale: 1.0,
        };
        resources
            .draw_erasing_projected(&target, &rect, &rect, None, viewport, mapping)
            .unwrap();
        let mut after = Default::default();
        target.GetTransform(&mut after);
        assert_eq!(
            (before.M11, before.M22, before.M31, before.M32),
            (after.M11, after.M22, after.M31, after.M32)
        );
        let (mut dx, mut dy) = (0., 0.);
        target.GetDpi(&mut dx, &mut dy);
        assert_eq!((dx, dy), (dpi, dpi));
        assert_eq!(target.GetAntialiasMode(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        let g = resources.pixel_geometry.unwrap();
        assert_eq!(g.step, (width as f32 / extent, width as f32 / extent));
        if extent < 1.0 {
            assert_eq!(g.hit((1.5, 1.5)), Some((0, 0)), "{g:?}, dpi={dpi}");
            assert_eq!(
                g.hit((width as f32 - 1.5, 1.5)),
                Some((1, 0)),
                "{g:?}, dpi={dpi}"
            );
        }
        target.EndDraw(None, None).unwrap();
        let mut bytes = vec![0; (width * width * 4) as usize];
        output
            .CopyPixels(std::ptr::null(), width * 4, &mut bytes)
            .unwrap();
        bytes
    }
}
#[test]
fn canvas_crisp_pixel_physical_density_and_grid_restore_state() {
    for dpi in [96., 144., 192.] {
        let sharp = render(true, false, dpi, 40);
        assert!(sharp
            .chunks_exact(4)
            .all(|p| p == [0, 0, 0, 255] || p == [255; 4]));
        let smooth = render(false, false, dpi, 40);
        assert!(smooth.chunks_exact(4).any(|p| p[0] > 10 && p[0] < 245));
        let grid = render(true, true, dpi, 40);
        assert_ne!(grid, sharp);
        for y in 1..9usize {
            for x in 1..9usize {
                let i = (y * 40 + x) * 4;
                assert_eq!(&grid[i..i + 4], &sharp[i..i + 4]);
            }
        }
        // Enabling crisp never changes either reduction or natural-size pixels.
        for width in [2, 4] {
            assert_eq!(
                render(true, false, dpi, width),
                render(false, false, dpi, width)
            );
        }
    }
}
#[test]
fn canvas_crisp_pixel_grid_has_no_draw_below_fade_threshold() {
    for (width, visible) in [(20, false), (22, false), (24, true), (32, true)] {
        let grid = render(true, true, 144., width);
        let clean = render(true, false, 144., width);
        assert_eq!(
            grid != clean,
            visible,
            "physical zoom {}",
            width as f32 / 4.
        );
    }
}

#[test]
fn canvas_crisp_pixel_fractional_source_keeps_density_and_grid_boundary() {
    for dpi in [96., 144., 192.] {
        let sharp = render_slice(true, false, dpi, 40, 0.5);
        let grid = render_slice(true, true, dpi, 40, 0.5);
        assert_ne!(grid, sharp);
        for x in [5usize, 15, 25, 35] {
            let i = (5 * 40 + x) * 4;
            assert_eq!(&grid[i..i + 4], &sharp[i..i + 4]);
        }
        let boundary = (5 * 40 + 20) * 4;
        assert_ne!(
            &grid[boundary..boundary + 4],
            &sharp[boundary..boundary + 4]
        );
    }
}
