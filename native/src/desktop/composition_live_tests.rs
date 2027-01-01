use super::frame_fixture::{frame, sized_frame};
use super::*;
use crate::desktop::{Apartment, Window};
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, WS_EX_NOREDIRECTIONBITMAP, WS_POPUP,
};
unsafe fn pixel(surface: &Surface) -> [u8; 4] {
    let bytes = pixels(surface);
    let offset = (8 * surface.composition.size().width as usize + 8) * 4;
    bytes[offset..offset + 4].try_into().unwrap()
}
unsafe fn pixels(surface: &Surface) -> Vec<u8> {
    let device: ID3D11Device = surface.composition.chain_for_test().GetDevice().unwrap();
    let context = device.GetImmediateContext().unwrap();
    let back: ID3D11Texture2D = surface.composition.chain_for_test().GetBuffer(0).unwrap();
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    back.GetDesc(&mut desc);
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.MiscFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let mut staging = None;
    device
        .CreateTexture2D(&desc, None, Some(&mut staging))
        .unwrap();
    let staging = staging.unwrap();
    context.CopyResource(&staging, &back);
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    context
        .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        .unwrap();
    let row = desc.Width as usize * 4;
    let mut output = vec![0; row * desc.Height as usize];
    for y in 0..desc.Height as usize {
        std::ptr::copy_nonoverlapping(
            (mapped.pData as *const u8).add(y * mapped.RowPitch as usize),
            output.as_mut_ptr().add(y * row),
            row,
        );
    }
    context.Unmap(&staging, 0);
    output
}
#[test]
fn live_chrome_gpu_pixels_match_theme_and_never_pollute_source_snapshot() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let window = Window(
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                128,
                64,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let device = create_device(D3D_DRIVER_TYPE_WARP).unwrap();
        let protection: ID3D11Multithread = device.GetImmediateContext().unwrap().cast().unwrap();
        let _ = protection.SetMultithreadProtected(true);
        let frame = sized_frame(&device, [60, 50, 40, 255], 4, 2);
        let mut surface = Surface::new(
            window.0,
            D2D_SIZE_U {
                width: 128,
                height: 64,
            },
            frame.clone(),
        )
        .unwrap();
        surface.draw().unwrap();
        let bytes = pixels(&surface);
        let at = |x: usize, y: usize| &bytes[(y * 128 + x) * 4..(y * 128 + x + 1) * 4];
        // The 1.5px perimeter composites 92%-opaque green over the source:
        // one fully covered row and a half-covered antialias boundary row.
        for (row, coverage) in [(0, 1.0_f32), (1, 0.5)] {
            let opacity = coverage * 0.92;
            let sample = at(32, row);
            for (channel, (source, green)) in
                [(60, 94), (50, 197), (40, 34)].into_iter().enumerate()
            {
                let expected = (source as f32 * (1.0 - opacity) + green as f32 * opacity).round();
                assert!(
                    (f32::from(sample[channel]) - expected).abs() <= 2.0,
                    "row {row}, channel {channel}: {sample:?}, expected {expected}"
                );
            }
            assert_eq!(sample[3], 255);
        }
        assert_eq!(at(32, 2), &[60, 50, 40, 255]);
        assert_eq!(at(10, 0), &[56, 255, 217, 255]);
        assert_eq!(at(0, 10), &[56, 255, 217, 255]);
        assert_eq!(at(8, 8), &[60, 50, 40, 255]);
        surface.draw_chrome(false).unwrap();
        let clean = pixels(&surface);
        assert!(clean
            .chunks_exact(4)
            .all(|pixel| pixel == [60, 50, 40, 255]));
        surface.draw_chrome(true).unwrap();
        assert_eq!(pixels(&surface), bytes);
        surface
            .resize(D2D_SIZE_U {
                width: 240,
                height: 120,
            })
            .unwrap();
        assert_watch_pixels(&surface);
        let raw =
            crate::live_texture::readback::read(frame, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        assert_eq!(&*raw.pixels, &[60, 50, 40, 255].repeat(8));
        if let Some(path) = std::env::var_os("OTTER_NATIVE_LIVE_CHROME_PNG") {
            let mut rgba = bytes;
            for pixel in rgba.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), 128, 64);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgba)
                .unwrap();
        }
    }
}
unsafe fn assert_watch_pixels(surface: &Surface) {
    use chrome::{ChromeFlags, WatchFeed, WatchRule};
    let flags = ChromeFlags {
        alert: Some((WatchRule::Change, 800)),
        armed: Some((Some(WatchRule::Change), WatchFeed::Active, true)),
        dpi: 96,
        selected: false,
        corner_hovered: true,
        unpinned_topmost: false,
    };
    let source = [60, 50, 40, 255];
    surface.draw_pin_chrome(false, flags).unwrap();
    assert!(pixels(surface).chunks_exact(4).all(|p| p == source));
    let (w, h) = (240usize, 120usize);
    for f in [
        flags,
        ChromeFlags {
            alert: None,
            ..flags
        },
        ChromeFlags {
            alert: None,
            armed: Some((Some(WatchRule::Green), WatchFeed::Held, true)),
            ..flags
        },
        ChromeFlags {
            alert: None,
            armed: Some((None, WatchFeed::Failed, false)),
            ..flags
        },
    ] {
        surface.draw_pin_chrome(true, f).unwrap();
        let data = pixels(surface);
        let at = |x: usize, y: usize| &data[(y * w + x) * 4..(y * w + x + 1) * 4];
        if f.alert.is_some() {
            for (&actual, expected) in at(w / 2, 0).iter().zip([17, 171, 241, 255]) {
                assert!(
                    actual.abs_diff(expected) <= 2,
                    "amber edge: {:?}",
                    at(w / 2, 0)
                );
            }
        }
        for (x, y) in [(8, 8), (w / 2, 12), (w - 28, 12), (w / 2, h / 2)] {
            assert_eq!(at(x, y), source, "({x},{y}) {f:?}");
        }
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let (dx, dy) = (x.min(w - 1 - x), y.min(h - 1 - y));
                // 20 px arms with the existing 2 px extension and 6.5 px casing.
                if (dx < 22 && dy < 7) || (dy < 22 && dx < 7) {
                    continue;
                }
                assert_eq!(at(x, y), source, "({x},{y}) {f:?}");
            }
        }
    }
    surface
        .draw_pin_chrome(
            true,
            ChromeFlags {
                dpi: 96,
                ..Default::default()
            },
        )
        .unwrap();
    let pinned = pixels(surface);
    let pinned_top = &pinned[(w / 2) * 4..(w / 2 + 1) * 4];
    surface
        .draw_pin_chrome(
            true,
            ChromeFlags {
                unpinned_topmost: true,
                dpi: 96,
                ..Default::default()
            },
        )
        .unwrap();
    let unpinned = pixels(surface);
    let at = |x: usize, y: usize| &unpinned[(y * w + x) * 4..(y * w + x + 1) * 4];
    assert_ne!(at(w / 2, 0), pinned_top);
    assert_eq!(at(8, 8), source);
    assert_eq!(at(w / 2, h / 2), source);
}

#[test]
fn hidden_live_surface_draws_shared_gpu_pixels_reuses_bitmap_and_retains_budget_owner() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let window = Window(
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                32,
                32,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let device = create_device(D3D_DRIVER_TYPE_WARP).unwrap();
        let protection: ID3D11Multithread = device.GetImmediateContext().unwrap().cast().unwrap();
        assert!(validate(&frame(&device, [0, 0, 255, 255]).resource).is_err());
        let _ = protection.SetMultithreadProtected(true);
        let red = frame(&device, [0, 0, 255, 255]);
        let weak = Arc::downgrade(&red);
        let mut surface = Surface::new(
            window.0,
            D2D_SIZE_U {
                width: 32,
                height: 32,
            },
            red.clone(),
        )
        .unwrap();
        let bitmap = surface.bitmap.as_raw();
        assert!(!surface.set_frame(red.clone()).unwrap());
        assert_eq!(surface.bitmap.as_raw(), bitmap);
        drop(red);
        surface.draw().unwrap();
        assert_eq!(pixel(&surface), [0, 0, 255, 255]);
        assert!(weak.upgrade().is_some());
        let other_device = create_device(D3D_DRIVER_TYPE_WARP).unwrap();
        let other_protection: ID3D11Multithread =
            other_device.GetImmediateContext().unwrap().cast().unwrap();
        let _ = other_protection.SetMultithreadProtected(true);
        assert!(surface
            .set_frame(frame(&other_device, [255, 0, 0, 255]))
            .is_err());
        assert_eq!(surface.bitmap.as_raw(), bitmap);
        let mut invalid = frame(&device, [0, 0, 255, 255]);
        Arc::get_mut(&mut invalid).unwrap().resource.format = DXGI_FORMAT_R16G16B16A16_FLOAT;
        assert!(surface.set_frame(invalid).is_err());
        assert_eq!(surface.bitmap.as_raw(), bitmap);
        surface.set_frame(frame(&device, [0, 128, 0, 128])).unwrap();
        assert!(weak.upgrade().is_none());
        surface
            .resize(D2D_SIZE_U {
                width: 16,
                height: 16,
            })
            .unwrap();
        surface.draw().unwrap();
        assert_eq!(pixel(&surface), [0, 128, 0, 128]);
        surface
            .set_frame(sized_frame(&device, [255, 0, 0, 255], 4, 2))
            .unwrap();
        surface.draw().unwrap();
        assert_eq!(pixel(&surface), [255, 0, 0, 255]);
        crate::desktop::composition::retire_for_test(&mut surface.composition);
        assert!(surface.draw().is_err());
        assert!(surface.present().is_err());
    }
}
