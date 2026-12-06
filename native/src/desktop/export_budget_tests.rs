//! Independent budgets verify WIC composition lifetimes without exhausting global budgets or touching disk.
use super::*;
use crate::{byte_budget::Budget, erase_layers::Layers};

fn fixture() -> (Image, Editor) {
    let image = Image {
        width: 4,
        height: 4,
        pixels: vec![255; 64].into(),
    };
    let mut editor = Editor::with_layers(Layers {
        size: (4, 4),
        base: image.pixels.clone(),
        annotation_size: Some((2, 1)),
        annotations: Some(vec![255; 8].into()),
    })
    .unwrap();
    editor
        .crop_to(crate::crop_geometry::Rect {
            x: 1.0,
            y: 1.0,
            width: 2.0,
            height: 2.0,
        })
        .unwrap();
    (image, editor)
}

#[test]
fn composition_reserves_output_and_independent_uploads_then_retains_only_output() {
    let _apartment = Apartment::new().unwrap();
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap() };
    let (image, editor) = fixture();
    // Cropped output 16 plus full base upload 64 plus independent annotation upload 8; never size annotations from base-image dimensions.
    let budget = Budget::new(88);
    let peak = std::cell::Cell::new(0);
    let output = compose_with_budget(&image, &editor, &wic, |bytes| {
        let lease = budget.reserve(bytes);
        peak.set(peak.get().max(budget.used()));
        lease
    })
    .unwrap();
    assert_eq!(peak.get(), 88);
    assert_eq!(budget.used(), 16);
    let mut pixels = [0; 16];
    unsafe {
        output
            .bitmap
            .CopyPixels(std::ptr::null(), 8, &mut pixels)
            .unwrap();
    }
    assert_eq!(pixels, [255; 16]);
    drop(output);
    assert_eq!(budget.used(), 0);
}

#[test]
fn either_admission_failure_releases_all_leases_without_modifying_document() {
    let _apartment = Apartment::new().unwrap();
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap() };
    let (image, editor) = fixture();
    let stamp = editor.document_stamp();
    let source = editor.layers().unwrap().clone();
    for (limit, requested, diagnostic) in [
        (15, &[16][..], "Export bitmap budget exhausted"),
        (87, &[16, 72][..], "Export upload budget exhausted"),
    ] {
        let budget = Budget::new(limit);
        let requests = std::cell::RefCell::new(Vec::new());
        let Err(error) = compose_with_budget(&image, &editor, &wic, |bytes| {
            requests.borrow_mut().push(bytes);
            budget.reserve(bytes)
        }) else {
            panic!("composition exceeded budget {limit}");
        };
        assert_eq!(error.code(), windows::Win32::Foundation::E_OUTOFMEMORY);
        assert_eq!(error.message(), diagnostic);
        assert_eq!(requests.into_inner(), requested);
        assert_eq!(budget.used(), 0);
        assert!(stamp.matches(&editor));
        assert!(editor.layers().unwrap().same_storage(&source));
    }
}
