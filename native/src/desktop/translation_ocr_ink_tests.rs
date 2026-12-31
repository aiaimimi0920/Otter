//! Compare native draft and committed glyph pixels without taking focus.
use super::*;
use crate::desktop::{
    image::Image,
    translation_blocks::Blocks,
    translation_export_bake::{Data, Map},
    translation_overrides::Table,
    Apartment,
};
use windows::Win32::{
    Graphics::{Direct2D::*, Imaging::*},
    System::Com::*,
};

#[path = "translation_ocr_insert_tests.rs"]
mod insert;

const W: usize = 180;
const H: usize = 72;
const GRAY: Rgb = [133, 135, 136];
const GREEN: Rgb = [0, 161, 59];

fn row() -> (Image, Blocks) {
    let mut raw = vec![255; W * H * 4];
    for y in 5..23 {
        for x in 4..84 {
            if (8..12).contains(&((x - 4) % 20)) {
                let at = (y * W + x) * 4;
                let [r, g, b] = if x < 44 { GRAY } else { GREEN };
                raw[at..at + 3].copy_from_slice(&[b, g, r]);
            }
        }
    }
    let image = Image {
        width: W as u32,
        height: H as u32,
        pixels: raw.into(),
    };
    let blocks = Blocks::read_local_ocr(
        &serde_json::json!({"sourceWidth":W, "sourceHeight":H, "textBlocks":[
            {"left":4,"top":4,"width":80,"height":20,"text":"灰灰绿绿"}
        ]}),
        "source-colors",
        1,
        (image.width, image.height),
        crate::crop_geometry::Rect {
            x: 0.,
            y: 0.,
            width: W as f64,
            height: H as f64,
        },
    )
    .unwrap();
    (image, blocks)
}

unsafe fn pixels(
    base: Option<&Image>,
    draw: impl FnOnce(&ID2D1RenderTarget, &ID2D1SolidColorBrush),
) -> Vec<u8> {
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
    let (w, h) = base.map_or((W as u32, H as u32), |b| (b.width, b.height));
    let format = &GUID_WICPixelFormat32bppPBGRA;
    let bitmap = match base {
        Some(b) => wic.CreateBitmapFromMemory(w, h, format, w * 4, &b.pixels),
        None => wic.CreateBitmap(w, h, format, WICBitmapCacheOnLoad),
    }
    .unwrap();
    let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap();
    let target = factory
        .CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: 96.,
                dpiY: 96.,
                ..Default::default()
            },
        )
        .unwrap();
    let brush = target
        .CreateSolidColorBrush(&rgba([0; 3], 1.), None)
        .unwrap();
    target.BeginDraw();
    if base.is_none() {
        target.Clear(Some(&rgba([255; 3], 1.)));
    }
    draw(&target, &brush);
    assert_eq!(brush.GetColor().g, 0., "shared brush leaked an OCR color");
    target.EndDraw(None, None).unwrap();
    let mut raw = vec![0; w as usize * h as usize * 4];
    bitmap
        .CopyPixels(std::ptr::null(), w * 4, &mut raw)
        .unwrap();
    raw
}

#[test]
fn ocr_ink_retains_local_colors_in_preview_commit_and_export() {
    let _apt = Apartment::new().unwrap();
    let (image, blocks) = row();
    let data = Data::prepare(&image, &blocks, Map::new(None), None).unwrap();
    let original = &data.blocks[0].glyphs;
    for (text, x, y, expected) in [
        ("灰新绿绿", 20usize, 0usize, GRAY),
        ("灰灰新绿", 40, 0, GREEN),
        ("灰灰绿新绿", 60, 0, GREEN),
        ("灰灰绿绿新", 80, 0, GREEN),
        ("灰灰\n绿绿", 0, 20, GREEN),
    ] {
        let (layout, preview) = original
            .draft_frame(1, text.encode_utf16().collect(), &Default::default())
            .unwrap();
        let preview = preview.unwrap();
        let mut table = Table::default();
        assert!(table.change(&blocks.key, 0, Some(text.into())));
        let edits = table.load(&blocks.key);
        let commit = data.edit_ocr(&image, &blocks, edits, 0, None).unwrap();
        let export = Data::prepare(&image, &blocks, data.map, edits).unwrap();
        let check = |name: &str, bytes: &[u8], offset: usize| {
            let ink = ocr::sample(
                bytes,
                W,
                PixelRect {
                    x: x + offset,
                    y: y + offset,
                    width: 20,
                    height: 20,
                },
                [255; 3],
            )
            .expect("missing ink");
            assert!(
                ink.iter().zip(expected).all(|(a, b)| a.abs_diff(b) < 46),
                "{text:?}: {name} ink {ink:?}, expected {expected:?}"
            );
        };
        unsafe {
            let draft = pixels(None, |target, brush| {
                preview.draw(target, brush, &layout).unwrap()
            });
            check("preview", &draft, 0);
            for (name, state) in [("commit", commit), ("export", export)] {
                let glyphs = &state.blocks[0].glyphs;
                assert_eq!(preview.inks, glyphs.edit.inks, "{text:?}: {name}");
                let rendered = pixels(None, |target, brush| {
                    glyphs.draw(target, brush, 1.).unwrap()
                });
                check(name, &rendered, 4);
            }
        }
    }
}
