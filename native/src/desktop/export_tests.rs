use super::*;
use crate::editor::Tool;

fn source() -> Image {
    let mut pixels = vec![0; 32 * 32 * 4];
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.copy_from_slice(&[20, 40, 60, 128]);
    }
    Image {
        width: 32,
        height: 32,
        pixels: pixels.into(),
    }
}

pub(in crate::desktop) fn decode_png(png: Vec<u8>) -> Image {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let stream = wic.CreateStream().unwrap();
        stream.InitializeFromMemory(&png).unwrap();
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .unwrap();
        let frame = decoder.GetFrame(0).unwrap();
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height).unwrap();
        let converter = wic.CreateFormatConverter().unwrap();
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .unwrap();
        let mut pixels = vec![0; width as usize * height as usize * 4];
        converter
            .CopyPixels(std::ptr::null(), width * 4, &mut pixels)
            .unwrap();
        Image {
            width,
            height,
            pixels: pixels.into(),
        }
    }
}

#[test]
fn mosaic_serial_and_text_annotations_export_and_roundtrip_history() {
    let _apartment = Apartment::new().unwrap();

    let click_img = Image {
        width: 32,
        height: 32,
        pixels: vec![0; 32 * 32 * 4].into(),
    };
    let mut editor = Editor::default();
    editor.set_style(
        editor
            .style()
            .with_mosaic_mode(crate::stroke_style::MosaicMode::PrivacyGrid)
            .with_width(12.0)
            .unwrap()
            .with_opacity(0.0)
            .unwrap(),
    );
    editor
        .begin(Tool::Mosaic, Point { x: 8.0, y: 8.0 })
        .unwrap();
    assert!(editor.commit());
    let output = decode_png(encode(&click_img, &editor).unwrap());
    assert_eq!(output.pixels[(8 * 32 + 8) * 4 + 3], 255);
    assert_eq!(output.pixels[(20 * 32 + 20) * 4 + 3], 0);
    unsafe {
        let factory: ID2D1Factory =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
        assert_eq!(
            super::super::selection_hit::pick(&factory, &editor, Point { x: 8.0, y: 8.0 }, 0.0)
                .unwrap(),
            Some(0)
        );
    }

    let image = Image {
        width: 64,
        height: 64,
        pixels: vec![0; 64 * 64 * 4].into(),
    };
    let other = Image {
        width: 64,
        height: 64,
        pixels: vec![255; 64 * 64 * 4].into(),
    };
    let mut editor = Editor::default();
    editor.set_style(
        editor
            .style()
            .with_mosaic_mode(crate::stroke_style::MosaicMode::PrivacyGrid)
            .with_width(20.0)
            .unwrap()
            .with_opacity(0.1)
            .unwrap()
            .with_dash(crate::stroke_style::DashPattern::Dash),
    );
    editor
        .begin(Tool::Mosaic, Point { x: 10.0, y: 20.0 })
        .unwrap();
    editor.extend(Point { x: 32.0, y: 20.0 }).unwrap();
    editor.extend(Point { x: 50.0, y: 20.0 }).unwrap();
    assert!(editor.commit());
    assert_eq!(editor.elements()[0].points.len(), 3);
    let output = decode_png(encode(&image, &editor).unwrap());
    let other_output = decode_png(encode(&other, &editor).unwrap());
    let pattern = crate::mosaic::generate(64, 64, 12.0, Point::default()).unwrap();
    for y in 14..26 {
        for x in 10..50 {
            let i = (y * 64 + x) * 4;
            assert_eq!(&output.pixels[i..i + 4], &pattern[i..i + 4]);
            assert_eq!(&output.pixels[i..i + 4], &other_output.pixels[i..i + 4]);
        }
    }
    assert_eq!(output.pixels[(50 * 64 + 50) * 4 + 3], 0);
    editor.undo();
    assert!(decode_png(encode(&image, &editor).unwrap())
        .pixels
        .iter()
        .all(|b| *b == 0));
    editor.redo();
    assert_eq!(
        decode_png(encode(&image, &editor).unwrap()).pixels,
        output.pixels
    );

    let mut serial_ed = Editor::default();
    serial_ed
        .insert_serial(Point { x: 32.0, y: 32.0 }, 14.0, "微软雅黑")
        .unwrap();
    let serial_out = decode_png(encode(&image, &serial_ed).unwrap());
    assert_eq!(serial_out.pixels[3], 0);
    assert_eq!(serial_out.pixels[(32 * 64 + 32) * 4 + 3], 255);
    assert!(serial_out
        .pixels
        .chunks_exact(4)
        .any(|pixel| pixel[2] > 100 && pixel[3] > 0));
    serial_ed.undo();
    assert!(decode_png(encode(&image, &serial_ed).unwrap())
        .pixels
        .iter()
        .all(|byte| *byte == 0));
    serial_ed.redo();
    assert_eq!(
        decode_png(encode(&image, &serial_ed).unwrap()).pixels,
        serial_out.pixels
    );

    let text_img = Image {
        width: 128,
        height: 64,
        pixels: vec![0; 128 * 64 * 4].into(),
    };
    let mut text_ed = Editor::default();
    let text =
        crate::text_annotation::TextAnnotation::new("你好 Otter", "Segoe UI", 16.0, false).unwrap();
    text_ed
        .insert_text(Point { x: 4.0, y: 4.0 }, Point { x: 120.0, y: 56.0 }, text)
        .unwrap();
    let rendered = decode_png(encode(&text_img, &text_ed).unwrap());
    assert!(rendered.pixels.chunks_exact(4).any(|pixel| pixel[3] > 0));
    text_ed.undo();
    assert!(decode_png(encode(&text_img, &text_ed).unwrap())
        .pixels
        .iter()
        .all(|byte| *byte == 0));
    text_ed.redo();
    assert_eq!(
        decode_png(encode(&text_img, &text_ed).unwrap()).pixels,
        rendered.pixels
    );
}

#[test]
fn stroke_styles_arrows_snapshots_and_shapes_export_expected_pixels() {
    use crate::stroke_style::{Color, StrokeStyle};
    let _apartment = Apartment::new().unwrap();

    let image32 = Image {
        width: 32,
        height: 32,
        pixels: vec![0; 32 * 32 * 4].into(),
    };
    let mut editor = Editor::default();
    editor
        .begin(Tool::Brush, Point { x: 16.0, y: 16.0 })
        .unwrap();
    editor.commit();
    let before = decode_png(encode(&image32, &editor).unwrap());
    let style = editor
        .style()
        .with_color(Color(255, 0, 0))
        .with_width(12.0)
        .unwrap();
    assert!(editor.restyle(0, style));
    let after = decode_png(encode(&image32, &editor).unwrap());
    let offset = (16 * 32 + 20) * 4;
    assert_eq!(before.pixels[offset + 3], 0);
    assert_eq!(&after.pixels[offset..offset + 4], &[0, 0, 255, 255]);
    editor.undo();
    assert_eq!(
        decode_png(encode(&image32, &editor).unwrap()).pixels,
        before.pixels
    );
    editor.redo();
    assert_eq!(
        decode_png(encode(&image32, &editor).unwrap()).pixels,
        after.pixels
    );

    let src = source();
    let roundtrip = decode_png(encode(&src, &Editor::default()).unwrap());
    assert_eq!((roundtrip.width, roundtrip.height), (32, 32));
    for (actual, expected) in roundtrip.pixels.iter().zip(src.pixels.iter()) {
        assert!(actual.abs_diff(*expected) <= 1, "{actual} != {expected}");
    }

    let image64 = Image {
        width: 64,
        height: 32,
        pixels: vec![0; 64 * 32 * 4].into(),
    };
    let mut multi = Editor::default();
    for (x, width, color) in [
        (16.0, 12.0, Color(255, 0, 0)),
        (48.0, 2.0, Color(0, 0, 255)),
    ] {
        multi.set_style(StrokeStyle::new(width, color).unwrap());
        multi.begin(Tool::Brush, Point { x, y: 16.0 }).unwrap();
        multi.commit();
    }
    let rendered = decode_png(encode(&image64, &multi).unwrap());
    let pixel = |x: usize, y: usize| &rendered.pixels[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
    assert_eq!(pixel(16, 16), &[0, 0, 255, 255]);
    assert!(pixel(48, 16)[3] > 0);
    assert!(pixel(48, 16)[0].abs_diff(pixel(48, 16)[3]) <= 1);
    assert_eq!(pixel(48, 16)[2], 0);
    assert_eq!(pixel(20, 16)[3], 255);
    assert_eq!(pixel(52, 16)[3], 0);

    let mut arrow_ed = Editor::default();
    arrow_ed
        .begin(Tool::Arrow, Point { x: 4.0, y: 16.0 })
        .unwrap();
    arrow_ed.extend(Point { x: 56.0, y: 16.0 }).unwrap();
    assert!(arrow_ed.commit());
    let arrow_out = decode_png(encode(&image64, &arrow_ed).unwrap());
    let alpha = |x: usize, y: usize| arrow_out.pixels[(y * 64 + x) * 4 + 3];
    assert_eq!(alpha(36, 10), 255, "filled head extends outside shaft");
    assert_eq!(alpha(16, 10), 0, "shaft does not fill the entire bounds");
    assert!(arrow_ed.undo());
    assert!(decode_png(encode(&image64, &arrow_ed).unwrap())
        .pixels
        .iter()
        .all(|v| *v == 0));
    assert!(arrow_ed.redo());
    assert_eq!(
        decode_png(encode(&image64, &arrow_ed).unwrap()).pixels,
        arrow_out.pixels
    );

    let mut snap_ed = Editor::default();
    snap_ed
        .begin(Tool::Brush, Point { x: 8.0, y: 8.0 })
        .unwrap();
    snap_ed.commit();
    snap_ed
        .begin(Tool::Brush, Point { x: 24.0, y: 24.0 })
        .unwrap();
    snap_ed.commit();
    snap_ed.undo();
    snap_ed
        .begin(Tool::Brush, Point { x: 16.0, y: 16.0 })
        .unwrap();
    assert!(snap_ed.export_snapshot().draft().is_none());
    let decoded = decode_png(encode(&src, &snap_ed).unwrap());
    let px32 = |x: usize, y: usize| &decoded.pixels[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
    assert_eq!(px32(8, 8), &[68, 68, 239, 255]);
    assert_eq!(px32(16, 16)[3], 128);
    assert_eq!(px32(24, 24)[3], 128);

    for tool in [Tool::Line, Tool::Rectangle, Tool::Ellipse] {
        let mut shape_ed = Editor::default();
        shape_ed.begin(tool, Point { x: 4.0, y: 4.0 }).unwrap();
        shape_ed.extend(Point { x: 20.0, y: 20.0 }).unwrap();
        assert!(shape_ed.commit());
        let decoded = decode_png(encode(&src, &shape_ed).unwrap());
        assert!(
            decoded
                .pixels
                .chunks_exact(4)
                .filter(|p| p[3] == 255)
                .count()
                > 20
        );
        assert_eq!(
            &decoded.pixels[(31 * 32 + 31) * 4..][..4],
            &[20, 40, 60, 128]
        );
    }
}

fn output_path(name: &str) -> std::path::PathBuf {
    let root = std::env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("otter-export-tests");
    std::fs::create_dir_all(&root).unwrap();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    root.join(format!("{name}-{}-{nonce}.png", std::process::id()))
}

#[test]
fn save_new_and_stream_copy_enforce_atomic_failure_contracts() {
    let path = output_path("中文导出");
    save_new(&path, &source(), &Editor::default()).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(save_new(&path, &source(), &Editor::default()).is_err());
    assert_eq!(before, std::fs::read(&path).unwrap());

    let bad_path = output_path("invalid");
    let bad = Image {
        width: 32,
        height: 32,
        pixels: vec![0; 4].into(),
    };
    assert!(save_new(&bad_path, &bad, &Editor::default()).is_err());
    assert!(!bad_path.exists());

    let _apartment = Apartment::new().unwrap();
    let loaded = Image::open(&path).unwrap();
    assert_eq!((loaded.width, loaded.height), (32, 32));

    let (stream, size) = encode_stream(&source(), &Editor::default()).unwrap();
    assert!(copy_stream(&stream, size + 1, &mut Vec::new()).is_err());
    struct FailedWriter;
    impl std::io::Write for FailedWriter {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("injected write failure"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    unsafe {
        stream.Seek(0, STREAM_SEEK_SET, None).unwrap();
    }
    assert!(copy_stream(&stream, size, &mut FailedWriter)
        .unwrap_err()
        .contains("injected write failure"));
}
