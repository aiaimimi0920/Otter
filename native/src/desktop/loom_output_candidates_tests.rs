//! Candidate preparation runs in execution workers; synthetic inline pixels only, without network, paths, or real profiles.
use super::*;
use serde_json::json;
fn png() -> String {
    let input = crate::desktop::loom_inline::prepare(
        2,
        1,
        [0, 0, 255, 255].repeat(2).into(),
        &crate::editor::Editor::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let crate::loom_art_wire::Input::InlinePng { base64, .. } = input.descriptor() else {
        panic!("png")
    };
    format!("data:image/png;base64,{base64}")
}
#[test]
fn candidate_thumbnails_decode_real_pixels_and_preserve_order_indices_and_selected() {
    let value = json!({"items":[{"index":5,"title":"中文\n候选","imageUrl":png()},
        {"index":2,"thumbnail":png()}],"selectedIndex":2});
    let set = Set::prepare(Some(&value), &AtomicBool::new(false))
        .unwrap()
        .unwrap();
    assert_eq!(
        (set.items[0].index, set.items[1].index, set.selected),
        (5, 2, Some(2))
    );
    assert_eq!(set.items[0].title, "中文 候选");
    let thumb = set.items[0].thumbnail.as_ref().unwrap();
    assert_eq!((thumb.width(), thumb.height()), (2, 1));
    assert_eq!(thumb.pixels(), [0, 0, 255, 255].repeat(2));
}
#[test]
fn paths_and_urls_have_no_thumbnails_but_keep_candidate_indices() {
    let value = json!({"items":[{"index":0,"imageUrl":"https://127.0.0.1:1/private"},
        {"index":1,"cachedThumbnailPath":"C:/Windows/win.ini","imageUrl":"file:///C:/Windows/win.ini"},
        {"index":2,"thumbnail":"data:image/png;base64,INVALID","imageUrl":png()}],"selectedIndex":20});
    let set = Set::prepare(Some(&value), &AtomicBool::new(false))
        .unwrap()
        .unwrap();
    assert_eq!(
        set.items.iter().map(|item| item.index).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert!(set.items[0].thumbnail.is_none() && set.items[1].thumbnail.is_none());
    assert!(set.items[2].thumbnail.is_some());
    assert_eq!(set.selected, None);
}
#[test]
fn candidate_capacity_duplicate_indices_and_cancel_reject_atomic_batch() {
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        Set::prepare(Some(&json!({"items":vec![Value::Null;65]})), &cancel),
        Err(Error::InvalidCandidates)
    ));
    assert!(matches!(
        Set::prepare(Some(&json!({"items":[{"index":1},{"index":1}]})), &cancel),
        Err(Error::InvalidCandidates)
    ));
    let value = json!({"items":[{"index":0},{"index":1}]});
    assert!(matches!(
        Set::prepare(Some(&value), &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    assert!(Set::prepare(
        Some(&json!({"items":[{"index":-1},{"index":1.2},{"index":4294967295u64}]})),
        &cancel
    )
    .unwrap()
    .is_none());
}
#[test]
fn thumbnail_budget_and_codec_rejections_are_independent() {
    use base64::Engine;

    let cancel = AtomicBool::new(false);
    let png = png();
    let exact = png.split_once(',').unwrap().1.len();
    let mut remaining = exact - 1;
    assert!(preview(&png, &cancel, &mut remaining).is_none());
    assert_eq!(remaining, exact - 1);
    remaining = exact;
    assert!(preview(&png, &cancel, &mut remaining).is_some());
    assert_eq!(remaining, 0);

    let pixel = [255, 0, 0, 128];
    let mut webp = Vec::new();
    image_webp::WebPEncoder::new(&mut webp)
        .encode(&pixel, 1, 1, image_webp::ColorType::Rgba8)
        .unwrap();
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(&webp)).unwrap();
    assert_eq!(decoder.dimensions(), (1, 1));
    let mut decoded = [0; 4];
    decoder.read_image(&mut decoded).unwrap();
    assert_eq!(decoded, pixel);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&webp);
    let uri = format!("data:image/webp;base64,{encoded}");
    remaining = encoded.len();
    assert!(preview(&uri, &cancel, &mut remaining).is_none());
    assert_eq!(
        remaining,
        encoded.len(),
        "reject MIME before charging bytes"
    );

    let _com = crate::desktop::Apartment::new().unwrap();
    let rejected = Image::from_candidate_thumbnail(&webp, &|| false)
        .err()
        .unwrap();
    assert_eq!(rejected.message(), "Unsupported candidate preview header");
    let cancelled = Image::from_candidate_thumbnail(&webp, &|| true)
        .err()
        .unwrap();
    assert_eq!(
        cancelled.message(),
        "Candidate preview exceeds input policy"
    );
}
