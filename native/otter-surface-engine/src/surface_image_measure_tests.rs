//! Image ownership, refresh and text selection across host presentation updates.
use super::*;
use crate::image_decode::ImageDecodeExt as _;
#[test]
fn surface_image_presentation_replacement_does_not_inherit_old_node_pixels() {
    use crate::{
        image_decode::Image, surface_image_paint::Bitmap, surface_presentation::Presentation,
    };
    let image = Image::from_surface(
        &vec![255; 80 * 40 * 4],
        "application/x-neuro-rgba8",
        Some((80, 40)),
        || false,
    )
    .unwrap();
    let weak = image.pixels.downgrade();
    let source = Bitmap::new(image).unwrap();
    let scene = || {
        Scene::parse(br#"{"id":"root","type":"column","children":[{"id":"image","type":"image"}]}"#)
            .unwrap()
    };
    let mut p = Presentation::with_images(
        scene(),
        base(),
        context(),
        [300., 180.],
        [("image".into(), source)].into(),
    )
    .unwrap();
    assert_eq!(p.geometry().nodes()[1].size(), [300., 150.]);
    p.reflow(base(), context(), [40., 180.]).unwrap();
    assert_eq!(p.geometry().nodes()[1].size(), [40., 20.]);
    // Missing candidate resources must fail and preserve the old frame; never silently reuse an old image with the same ID.
    assert!(p.replace(scene(), base(), context(), [300., 180.]).is_err());
    assert_eq!(p.geometry().nodes()[1].size(), [40., 20.]);
    assert!(weak.upgrade().is_some());
    let empty = Scene::parse(br#"{"id":"empty","type":"view"}"#).unwrap();
    p.replace(empty, base(), context(), [300., 180.]).unwrap();
    assert!(weak.upgrade().is_none());
}
#[test]
fn surface_image_presentation_scroll_preserves_geometry_and_image_owner() {
    use crate::{
        image_decode::Image, surface_image_paint::Bitmap, surface_presentation::Presentation,
    };
    let image = Image::from_surface(
        &vec![255; 80 * 40 * 4],
        "application/x-neuro-rgba8",
        Some((80, 40)),
        || false,
    )
    .unwrap();
    let weak = image.pixels.downgrade();
    let source = Bitmap::new(image).unwrap();
    let scene=Scene::parse(br#"{"id":"root","type":"scroll","layout":{"width":300,"height":180},"children":[{"id":"image","type":"image"},{"id":"second","type":"image"}]}"#).unwrap();
    let mut p = Presentation::with_images(
        scene,
        base(),
        context(),
        [300., 180.],
        [("image".into(), source.clone()), ("second".into(), source)].into(),
    )
    .unwrap();
    assert!(p.set_scrollbar("root", 1, 60.).unwrap());
    assert_eq!(p.geometry().nodes()[1].size(), [300., 150.]);
    assert_eq!(p.geometry().nodes()[1].origin(), [0., -60.]);
    assert!(weak.upgrade().is_some());
    drop(p);
    assert!(weak.upgrade().is_none());
}
#[test]
fn surface_image_refresh_preserves_unchanged_text_selection() {
    use crate::{
        image_decode::Image, surface_image_paint::Bitmap, surface_presentation::Presentation,
    };
    let scene = || {
        Scene::parse(br#"{"id":"root","type":"column","children":[{"id":"text","type":"text","props":{"text":"Selected text","selectable":true}},{"id":"image","type":"image"}]}"#).unwrap()
    };
    let mut p = Presentation::new(
        scene().with_image_availability(|_| false),
        base(),
        context(),
        [300., 180.],
    )
    .unwrap();
    assert!(p.begin_text_selection([1., 5.]).unwrap());
    p.finish_text_selection([80., 5.]).unwrap();
    let selected = p.selected_text().unwrap();
    assert!(selected.is_some());
    let bitmap = Bitmap::new(Image {
        width: 1,
        height: 1,
        pixels: vec![255; 4].into(),
    })
    .unwrap();
    p.refresh_images(
        scene(),
        base(),
        context(),
        [300., 180.],
        [("image".into(), bitmap)].into(),
    )
    .unwrap();
    assert_eq!(p.selected_text().unwrap(), selected);
    p.refresh_images(
        scene().with_image_availability(|_| false),
        base(),
        context(),
        [300., 180.],
        Default::default(),
    )
    .unwrap();
    assert_eq!(p.selected_text().unwrap(), selected);
}
#[test]
fn inline_image_placeholder_refresh_preserves_cross_node_selection_without_alt() {
    use crate::{
        image_decode::Image, surface_image_paint::Bitmap, surface_presentation::Presentation,
    };
    let scene = || {
        Scene::parse(br#"{"id":"root","type":"column","children":[{"id":"first","type":"text","props":{"text":"First selected","selectable":true}},{"id":"image","type":"image","props":{"src":"data:image/png,bad","alt":"NOT SELECTABLE"},"layout":{"width":40,"height":32}},{"id":"last","type":"text","props":{"text":"Last selected","selectable":true}}]}"#).unwrap()
    };
    let mut frame = Presentation::new(
        scene().with_image_availability(|_| false),
        base(),
        context(),
        [300., 180.],
    )
    .unwrap();
    assert!(frame.begin_text_selection([1., 5.]).unwrap());
    let end = frame.text().items().last().unwrap().origin();
    assert!(frame
        .finish_text_selection([end[0] + 60., end[1] + 5.])
        .unwrap());
    assert!(frame.text_selection_keyboard_ready("first", true));
    // selected_text exports only single-node ranges; cross-node ranges do not expand clipboard capabilities through it.
    assert!(frame.selected_text().unwrap().is_none());
    assert!(!frame
        .text()
        .items()
        .iter()
        .find(|item| item.node_id() == "image")
        .unwrap()
        .selectable());
    let bitmap = Bitmap::new(Image {
        width: 1,
        height: 1,
        pixels: vec![255; 4].into(),
    })
    .unwrap();
    frame
        .refresh_images(
            scene().with_image_availability(|_| true),
            base(),
            context(),
            [300., 180.],
            [("image".into(), bitmap)].into(),
        )
        .unwrap();
    assert!(frame.text_selection_keyboard_ready("first", true));
    assert!(frame.selected_text().unwrap().is_none());
    assert!(!frame
        .text()
        .items()
        .iter()
        .any(|item| item.node_id() == "image"));
    frame
        .refresh_images(
            scene().with_image_availability(|_| false),
            base(),
            context(),
            [300., 180.],
            Default::default(),
        )
        .unwrap();
    assert!(frame.text_selection_keyboard_ready("first", true));
    assert!(frame.selected_text().unwrap().is_none());
    assert!(!frame
        .text()
        .items()
        .iter()
        .find(|item| item.node_id() == "image")
        .unwrap()
        .selectable());
}
