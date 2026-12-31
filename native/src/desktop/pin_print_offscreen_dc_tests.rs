//! Exercise real GDI rasterization and page-footers without enumerating or opening a printer.
use super::{
    image::Image,
    pin_print_raster::{paper_slice, render_page_to_dc},
};
use otter_core::print_page_plan::{self, Device, Rect, Settings};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
use windows::Win32::Graphics::Gdi::{FillRect, GetStockObject, HBRUSH, WHITE_BRUSH};

#[test]
fn pin_print_offscreen_300_dpi_smart_pages_have_margins_ink_footer_and_cancel() {
    let (width, height) = (240, 620);
    let mut bytes = [42, 23, 15, 255].repeat((width * height) as usize);
    let mut settings = Settings::recommend(width, height);
    let device = Device::nominal(settings, [300; 2]);
    let source = [width, height];
    // Guarantee two pages, and put bright glyph bars on both.
    for y in [85, 410] {
        let start = ((y * width + 60) * 4) as usize;
        for pixel in bytes[start..start + 80 * 4].chunks_exact_mut(4) {
            pixel.copy_from_slice(&[252, 250, 248, 255]);
        }
    }
    let image = Image {
        width,
        height,
        pixels: bytes.into(),
    };
    let plan = print_page_plan::plan(source, &image.pixels, settings, device, || false).unwrap();
    assert_eq!(plan.pages.len(), 2);
    assert_eq!(plan.pages[0].source.h, plan.pages[1].source.y);
    let stop = AtomicBool::new(false);
    for (i, page) in plan.pages.iter().enumerate() {
        let [w, h] = device.paper;
        let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
            width: w,
            height: h,
        })
        .unwrap();
        unsafe {
            FillRect(
                dib.dc(),
                &RECT {
                    left: 0,
                    top: 0,
                    right: w as i32,
                    bottom: h as i32,
                },
                HBRUSH(GetStockObject(WHITE_BRUSH).0),
            );
        }
        let pixel = |x, y| {
            let mut p = [0; 4];
            dib.copy_rect(x, y, 1, &mut p).unwrap();
            p
        };
        let slice = paper_slice(&image, page.source, true, &stop).unwrap();
        let footer = plan.footer.unwrap();
        let label = format!("{} / 2 · 2026-12-11 10:30", i + 1);
        render_page_to_dc(
            dib.dc(),
            &slice,
            page.target,
            Some((footer, &label)),
            [0; 2],
            300,
        )
        .unwrap();
        assert_eq!(&pixel(80, 80)[..3], &[255; 3]);
        assert_eq!(
            &pixel(page.target.x + 20, page.target.y + 20)[..3],
            &[255; 3]
        );
        let mut band = vec![0; (w * footer.h * 4) as usize];
        dib.copy_rect(0, footer.y, w, &mut band).unwrap();
        assert!(
            band.chunks_exact(4)
                .any(|p| p[..3].iter().all(|v| *v < 180)),
            "page {i} footer"
        );
    }
    stop.store(true, Ordering::Release);
    assert_eq!(
        paper_slice(&image, plan.pages[1].source, true, &stop)
            .err()
            .unwrap()
            .code(),
        windows::Win32::Foundation::E_ABORT
    );
    settings.footer = false;
    assert!(print_page_plan::plan(source, &image.pixels, settings, device, || true).is_err());
}

#[test]
fn pin_print_offscreen_600_dpi_can_render_a_local_physical_tile() {
    let image = Image {
        width: 2,
        height: 2,
        pixels: [255, 255, 255, 255].repeat(4).into(),
    };
    let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
        width: 440,
        height: 640,
    })
    .unwrap();
    render_page_to_dc(
        dib.dc(),
        &image,
        Rect {
            x: 300,
            y: 300,
            w: 420,
            h: 580,
        },
        None,
        [300; 2],
        600,
    )
    .unwrap();
    let mut edge = [0; 4];
    dib.copy_rect(419, 579, 1, &mut edge).unwrap();
    assert_eq!(&edge[..3], &[255; 3]);
    dib.copy_rect(420, 580, 1, &mut edge).unwrap();
    assert_eq!(&edge[..3], &[0; 3]);
}

#[test]
fn pin_print_raster_rejects_empty_or_out_of_bounds_sources() {
    let image = Image {
        width: 2,
        height: 2,
        pixels: vec![255; 16].into(),
    };
    let stop = AtomicBool::new(false);
    for rect in [
        Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 2,
        },
        Rect {
            x: 1,
            y: 0,
            w: 2,
            h: 2,
        },
        Rect {
            x: 0,
            y: 2,
            w: 1,
            h: 1,
        },
    ] {
        assert_eq!(
            paper_slice(&image, rect, false, &stop)
                .err()
                .unwrap()
                .code(),
            windows::Win32::Foundation::E_INVALIDARG
        );
    }
    let truncated = Image {
        width: 2,
        height: 2,
        pixels: vec![255; 12].into(),
    };
    assert_eq!(
        paper_slice(
            &truncated,
            Rect {
                x: 0,
                y: 0,
                w: 2,
                h: 2
            },
            false,
            &stop
        )
        .err()
        .unwrap()
        .code(),
        windows::Win32::Foundation::E_INVALIDARG
    );
}
