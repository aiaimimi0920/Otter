//! Pixel contracts for density composition, cropped budgets and cancellation.
use super::*;
use crate::{
    editor::Tool,
    stroke_style::{Color, StrokeStyle},
};
fn image(w: u32, h: u32) -> Image {
    let pixels = (0..h)
        .flat_map(|y| {
            (0..w).flat_map(move |x| {
                let v = if (x + y) % 2 == 0 { 0 } else { 255 };
                [v, v, v, 255]
            })
        })
        .collect::<Vec<_>>();
    Image {
        width: w,
        height: h,
        pixels: pixels.into(),
    }
}
fn style(natural: (u32, u32), output: (u32, u32), crisp: bool, grid: bool) -> style::Snapshot {
    let mut s = style::Snapshot::default();
    s.zoom = Some(Request {
        snapshot: PinZoomSnapshot {
            natural_size: natural,
            display_size: output,
            pixel_view: otter_core::pin_pixel_view::PixelViewConfig {
                crisp_upscale: crisp,
                show_grid: grid,
            },
        },
        bake_grid: grid,
    });
    s
}
fn render(s: style::Snapshot, image: &Image, editor: &Editor) -> Image {
    decode_png(s.encoded_png(image, editor, 1.).unwrap().to_vec())
}
#[test]
fn export_current_pin_zoom_crisp_pixels_grid_and_original_are_separate() {
    let _apt = Apartment::new().unwrap();
    let base = image(4, 4);
    let editor = Editor::default();
    let crisp = render(style((4, 4), (40, 40), true, false), &base, &editor);
    assert_eq!((crisp.width, crisp.height), (40, 40));
    assert!(crisp
        .pixels
        .chunks_exact(4)
        .all(|p| p == [0, 0, 0, 255] || p == [255; 4]));
    let smooth = render(style((4, 4), (40, 40), false, false), &base, &editor);
    assert!(smooth
        .pixels
        .chunks_exact(4)
        .any(|p| p[0] > 10 && p[0] < 245));
    let grid = render(style((4, 4), (40, 40), true, true), &base, &editor);
    assert_ne!(grid.pixels, crisp.pixels);
    for y in 2..8usize {
        for x in 2..8usize {
            let i = (y * 40 + x) * 4;
            assert_eq!(&grid.pixels[i..i + 4], &crisp.pixels[i..i + 4]);
        }
    }
    let original = render(Default::default(), &base, &editor);
    assert_eq!((original.width, original.height), (4, 4));
    assert_eq!(original.pixels, base.pixels);
}
#[test]
fn export_current_pin_zoom_vector_sharpness_is_native_not_flattened() {
    let _apt = Apartment::new().unwrap();
    let base = image(32, 32);
    let mut editor = Editor::default();
    editor.set_style(StrokeStyle::default().with_color(Color(255, 0, 0)));
    editor.begin(Tool::Arrow, Point { x: 3., y: 3. }).unwrap();
    editor.extend(Point { x: 28., y: 19. }).unwrap();
    assert!(editor.commit());
    editor
        .insert_text(
            Point { x: 2., y: 20. },
            Point { x: 28., y: 12. },
            crate::text_annotation::TextAnnotation::new("A", "Segoe UI", 10., false).unwrap(),
        )
        .unwrap();
    let s = style((32, 32), (256, 256), true, false);
    let native = render(s, &base, &editor);
    assert_eq!((native.width, native.height), (256, 256));
    let original = render(Default::default(), &base, &editor);
    let enlarged_flat = render(
        style((32, 32), (256, 256), true, false),
        &original,
        &Editor::default(),
    );
    assert_ne!(native.pixels, enlarged_flat.pixels);
    // Red coverage changes within a source-pixel block, proving target-density vector AA.
    assert!(
        (1..255usize).any(|y| (1..255usize).filter(|x| x % 8 != 0).any(|x| {
            let i = (y * 256 + x) * 4;
            let p = &native.pixels[i..i + 4];
            p[2] > p[0] && p[0] > 0 && p[0] < 245 && p != &native.pixels[i - 4..i]
        }))
    );
}
#[test]
fn export_current_pin_zoom_legal_crop_does_not_scale_hidden_source() {
    let _apt = Apartment::new().unwrap();
    let base = image(1024, 32);
    let mut editor = Editor::with_layers(crate::erase_layers::Layers {
        size: (1024, 32),
        base: base.pixels.clone(),
        annotations: None,
        annotation_size: None,
    })
    .unwrap();
    editor
        .crop_to(Rect {
            x: 500.,
            y: 8.,
            width: 4.,
            height: 4.,
        })
        .unwrap();
    // The former whole-image scaler requested 65536 x 2048 despite a 256 x 256 output.
    for crisp in [false, true] {
        let result = render(style((4, 4), (256, 256), crisp, false), &base, &editor);
        assert_eq!((result.width, result.height), (256, 256));
        assert!(result.pixels.chunks_exact(4).all(|p| p[3] == 255));
    }
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap() };
    let mut layout = source_resolution::Layout {
        output: (256, 256),
        visible: Rect {
            x: 0.,
            y: 0.,
            width: 4.,
            height: 4.,
        },
        base: rect(Rect {
            x: 0.,
            y: 0.,
            width: 1024.,
            height: 32.,
        }),
        base_clip: None,
        sampling: Sampling::Region(Projection {
            source: Rect {
                x: 500.,
                y: 8.,
                width: 4.,
                height: 4.,
            },
            target: Rect {
                x: 0.,
                y: 0.,
                width: 4.,
                height: 4.,
            },
        }),
        interpolation: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        border: None,
        radius: 0.,
        pixel_view: Default::default(),
    };
    let sampled = resample::visible(&wic, &base, &mut layout, &false.into())
        .unwrap()
        .unwrap();
    assert_eq!((sampled.width, sampled.height), (256, 256));
    assert_eq!(sampled.pixels.len(), 256 * 256 * 4);
    assert!(resample::visible(&wic, &base, &mut layout, &true.into()).is_err());
}
#[test]
fn export_current_pin_zoom_cancel_and_budget_reject_before_composition() {
    let _apt = Apartment::new().unwrap();
    let base = image(4, 4);
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap() };
    for (size, stop) in [((8193, 4), false), ((8000, 4001), false), ((40, 40), true)] {
        let s = style((4, 4), size, true, false);
        assert!(s
            .compose_cancellable(&base, &Editor::default(), &wic, 1., &stop.into())
            .is_err());
    }
}
#[test]
fn export_current_pin_zoom_redaction_stays_opaque_above_grid() {
    let _apt = Apartment::new().unwrap();
    let base = image(32, 32);
    let mut editor = Editor::default();
    editor.set_style(StrokeStyle::default().with_solid_mask(Some(Color(64, 64, 64))));
    editor.begin(Tool::Mosaic, Point { x: 8., y: 16. }).unwrap();
    editor.extend(Point { x: 24., y: 16. }).unwrap();
    assert!(editor.commit());
    for crisp in [false, true] {
        let output = render(style((32, 32), (256, 256), crisp, true), &base, &editor);
        let center = (128 * 256 + 128) * 4;
        assert_eq!(&output.pixels[center..center + 4], &[64, 64, 64, 255]);
    }
}
