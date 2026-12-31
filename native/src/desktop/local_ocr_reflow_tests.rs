//! Selection must follow the actual, editable DirectWrite line breaks, not
//! an independent fit of the replacement into the original OCR rectangle.
use super::*;
use crate::desktop::{
    self as host,
    extension_visuals::Views,
    image::Image,
    translation_blocks::Blocks,
    translation_export_bake::{Data, Map},
    translation_layer::Layer,
    translation_overrides::Table,
};

fn blocks(image: &Image, payload: &Value) -> Blocks {
    Blocks::read_local_ocr(
        payload,
        "layout-original",
        1,
        (image.width, image.height),
        crate::crop_geometry::Rect {
            x: 0.,
            y: 0.,
            width: image.width.into(),
            height: image.height.into(),
        },
    )
    .unwrap()
}

#[test]
fn offline_ocr_wrapped_edit_reselects_all_rows_at_each_zoom() {
    let _apt = host::Apartment::new().unwrap();
    check_wrapped_edit(120, "1234567890123456789012", false);
    check_wrapped_edit(50, "12345678901234567890123456789012345678", true);
}

fn check_wrapped_edit(height: u32, text: &str, clipped: bool) {
    let image = Image {
        width: 146,
        height,
        pixels: vec![255; 146 * height as usize * 4].into(),
    };
    let blocks = blocks(
        &image,
        &serde_json::json!({
            "sourceWidth":146,"sourceHeight":height,"textBlocks":[
                {"left":20,"top":10,"width":65,"height":20,"text":"12345"}
            ]
        }),
    );
    let mut edits = Table::default();
    assert!(edits.change(&blocks.key, 0, Some(text.into())));
    let data = Data::prepare(&image, &blocks, Map::new(None), edits.load(&blocks.key)).unwrap();
    let rect = data.blocks[0].glyphs.occupied_rect();
    assert!(rect.height >= 40);
    assert_eq!(data.blocks[0].glyphs.ocr_overflow(), clipped);
    let state = State::new(Some(image), true).unwrap();
    let canvas = state.canvas.borrow();
    let layer = Layer::new(
        host::extension_document::Source::capture(&canvas, None),
        std::sync::Arc::new(blocks),
        data,
        Default::default(),
    );
    let mut view = Views::prepare(vec![], [146., height as f32]).unwrap();
    view.retain_ocr_rows(&canvas, &layer).unwrap();
    let bound = view.bind(&canvas, None);
    let view = bound.shared();
    for zoom in [1., 2., 0.75] {
        bound
            .resize(&canvas, None, [146. * zoom, height as f32 * zoom])
            .unwrap();
        let a = [20.2 * zoom, 20. * zoom];
        let mut b = [145.8 * zoom, (rect.bottom() as f32 - 10.) * zoom];
        if clipped {
            b[0] = 149. * zoom;
            let first = [b[0], a[1]];
            assert!(view.begin(a, false).unwrap());
            view.update(first).unwrap();
            view.finish(first, Default::default()).unwrap();
            let (prefix, boxes) = view.ocr_selection().unwrap().unwrap();
            assert!(text.starts_with(&prefix) && prefix.len() < text.len());
            assert_eq!(boxes.len(), 1);
        }
        for (start, end) in [(a, b), (b, a)] {
            if clipped && start == b {
                // A captured drag can end outside the window, but cannot start there.
                continue;
            }
            assert!(view.begin(start, false).unwrap());
            view.update(end).unwrap();
            view.finish(end, Default::default()).unwrap();
            let (selected, boxes) = view.ocr_selection().unwrap().unwrap();
            assert_eq!(selected, text, "zoom={zoom} start={start:?}");
            assert_eq!(boxes.len(), rect.height / 20, "zoom={zoom}");
            assert!((boxes.last().unwrap().bottom / zoom - rect.bottom() as f32).abs() < 1.);
        }
    }
}

#[cfg(feature = "barcode-multiple")]
#[test]
fn offline_ocr_url_edit_keeps_source_size_and_duplicate_qr_positions() {
    use otter_core::native_ocr_text::to_attachment_payload;
    let codes = [
        ([1395., 119., 315., 315.], "https://example.org/"),
        ([82., 685., 75., 75.], "https://example.org/"),
        ([82., 818., 75., 75.], "https://other.test/"),
    ]
    .map(|(bounds, link)| otter_core::native_ocr_codes::DecodedCode {
        format: "QRCode".into(),
        text: link.into(),
        bounds: Some(bounds),
    });
    let fixture = Image {
        width: 1817,
        height: 991,
        pixels: vec![255; 1817 * 991 * 4].into(),
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    check_webpage(
        fixture,
        &codes,
        &serde_json::json!({
            "sourceWidth":1817,"sourceHeight":991,"textBlocks":[
                {"left":499,"top":207,"width":280,"height":25,"text":"https://www.example.test/"}
            ]
        }),
    );
    // Local replay only. No fixture or decoded link leaves the test process.
    if let Some(path) = std::env::var_os("OTTER_TEST_WEBPAGE_PNG") {
        let image = {
            let _apt = host::Apartment::new().unwrap();
            Image::open(std::path::Path::new(&path)).unwrap()
        };
        assert_eq!((image.width, image.height), (1817, 991));
        let (doc, _, found) = run_unified_offline(1817, 991, &image.pixels, true, &cancel).unwrap();
        check_webpage(image, &found, &to_attachment_payload(&doc));
    }
}

#[cfg(feature = "barcode-multiple")]
fn check_webpage(
    image: Image,
    codes: &[otter_core::native_ocr_codes::DecodedCode],
    payload: &Value,
) {
    let _apt = host::Apartment::new().unwrap();
    let state = State::new(Some(image.clone()), true).unwrap();
    seed_for_test(&state, "", codes);
    let large = code_at(&state, [1552., 276.]).expect("large QR hit");
    let small = code_at(&state, [120., 722.]).expect("preview QR hit");
    assert_eq!(large, small);
    assert_ne!(large, code_at(&state, [120., 856.]).expect("second QR hit"));
    assert!(code_at(&state, [1024., 450.]).is_none());
    let blocks = blocks(&image, payload);
    let pos = |xy| {
        blocks
            .items
            .iter()
            .position(|b| b.rect.contains(xy))
            .unwrap()
    };
    let url = pos([601., 216.]);
    let block = &blocks.items[url];
    let data = Data::prepare(&image, &blocks, Map::new(None), None).unwrap();
    if blocks.items.len() > 1 {
        let [r, g, b] = data.theme(pos([621., 450.])).ink;
        assert!(
            g.saturating_sub(r) > 50 && g > b,
            "green button: {r} {g} {b}"
        );
        let grey = data.theme(pos([1485., 827.])).ink;
        assert!(grey.iter().all(|v| (90..195).contains(v)), "grey: {grey:?}");
    }
    let initial = data.blocks[url]
        .glyphs
        .draft(1, block.machine.encode_utf16().collect())
        .unwrap();
    let mut longer = block.machine.clone();
    let at = longer.find("www.").unwrap() + 4;
    longer.insert_str(at, "1123123123123");
    let mut table = Table::default();
    assert!(table.change(&blocks.key, block.index, Some(longer.clone())));
    let after = data
        .edit_ocr(&image, &blocks, table.load(&blocks.key), block.index, None)
        .unwrap();
    let glyphs = &after.blocks[url].glyphs;
    let edited = glyphs.draft(1, longer.encode_utf16().collect()).unwrap();
    assert_eq!(edited.baseline(), initial.baseline());
    assert_eq!(
        initial.insertion_geometry(6).unwrap(),
        edited.insertion_geometry(6).unwrap()
    );
    let r = glyphs.occupied_rect();
    assert_eq!(
        (r.x, r.y, r.height),
        (block.rect.x, block.rect.y, block.rect.height)
    );
    assert!(
        r.width > block.rect.width + 90,
        "URL should use free space: {r:?}"
    );
}
