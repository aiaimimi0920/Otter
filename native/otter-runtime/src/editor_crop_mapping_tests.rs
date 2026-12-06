//! Independent coordinate/pixel oracles cover full-base mapping, erasure, and effect transactions; expectations never use delivery implementations.
use super::*;

fn editor() -> Editor {
    editor_with_pattern(|x, _| if (1..=4).contains(&x) { 64 } else { 192 })
}

fn editor_with_pattern(value: impl Fn(u8, u8) -> u8) -> Editor {
    let layers = crate::erase_layers::Layers {
        size: (8, 8),
        base: (0..64)
            .flat_map(|i| {
                let value = value(i % 8, i / 8);
                [value, value, value, 255]
            })
            .collect::<Vec<_>>()
            .into(),
        annotations: None,
        annotation_size: None,
    };
    Editor::with_layers(layers)
        .unwrap()
        .with_restored_size(Size {
            width: 8.0,
            height: 8.0,
        })
        .unwrap()
        .with_restored_legacy_crop(
            Rect {
                x: 2.0,
                y: 0.0,
                width: 2.0,
                height: 8.0,
            },
            Size {
                width: 8.0,
                height: 8.0,
            },
        )
        .unwrap()
}

#[test]
fn legacy_mapping_keeps_full_texture_and_nested_crop_only_changes_clip() {
    let mut editor = editor();
    let frame = crate::image_projection::Projection {
        source: Rect {
            x: 2.0,
            y: 0.0,
            width: 2.0,
            height: 8.0,
        },
        target: Rect {
            x: 0.0,
            y: 0.0,
            width: 8.0,
            height: 8.0,
        },
    };
    assert_eq!(editor.raster_base_projection(), Some(frame));
    let source = editor.layers().unwrap().base.clone();
    assert_eq!(
        editor.crop_view().unwrap().legacy_pixel_region(),
        Some(frame.source)
    );
    let clip = Rect {
        x: 2.0,
        y: 2.0,
        width: 4.0,
        height: 4.0,
    };
    assert!(editor.crop_to(clip).unwrap());
    assert_eq!(editor.visible_frame(), Some(clip));
    assert_eq!(editor.raster_base_projection(), Some(frame));
    assert!(editor.layers().unwrap().base.same_storage(&source));
    let nested = Rect {
        x: 2.5,
        y: 2.0,
        width: 1.0,
        height: 4.0,
    };
    assert_eq!(
        editor.crop_view().unwrap().legacy_pixel_region(),
        Some(nested)
    );
    assert!(editor.undo());
    assert_eq!(
        editor.crop_view().unwrap().legacy_pixel_region(),
        Some(frame.source)
    );
    assert!(editor.redo());
    assert_eq!(
        editor
            .export_snapshot()
            .crop_view()
            .unwrap()
            .legacy_pixel_region(),
        Some(nested)
    );
    assert!(editor.reset_crop());
    assert_eq!(editor.raster_base_projection(), None);
    assert!(editor.undo());
    assert_eq!(editor.raster_base_projection(), Some(frame));
    assert_eq!(editor.visible_frame(), Some(clip));
    assert_eq!(
        editor.crop_view().unwrap().legacy_pixel_region(),
        Some(nested)
    );
}

#[test]
fn natural_non_square_source_accounts_for_original_contain_padding() {
    let mut view = editor().crop_view().unwrap();
    view.legacy_natural_size = Some(Size {
        width: 16.0,
        height: 8.0,
    });
    view.legacy_pixels = Some(Rect {
        x: 4.0,
        y: 0.0,
        width: 4.0,
        height: 8.0,
    });
    // The 16x8 original lies at y=2..6 in an 8x8 base; selection x=2..4 scales by 4 and 2 respectively.
    assert_eq!(
        view.base_projection((8, 8)),
        Some(crate::image_projection::Projection {
            source: Rect {
                x: 2.0,
                y: 2.0,
                width: 2.0,
                height: 4.0
            },
            target: Rect {
                x: 0.0,
                y: 0.0,
                width: 8.0,
                height: 8.0
            },
        })
    );
}

#[test]
fn edited_backing_texture_save_uses_its_own_pixels_not_retired_natural_coordinates() {
    let mut editor = editor();
    let view = editor.crop.as_mut().unwrap();
    view.legacy_natural_size = Some(Size {
        width: 16.0,
        height: 8.0,
    });
    view.legacy_pixels = Some(Rect {
        x: 4.0,
        y: 0.0,
        width: 4.0,
        height: 8.0,
    });
    let saved = editor.raster_crop_view().unwrap();
    assert_eq!(
        saved.legacy_pixel_region(),
        Some(Rect {
            x: 2.0,
            y: 2.0,
            width: 2.0,
            height: 4.0
        })
    );
    assert_eq!(
        saved.base_projection((8, 8)),
        editor.raster_base_projection()
    );
    assert_eq!(
        editor.crop_view().unwrap().legacy_pixel_region().unwrap().x,
        4.0
    );
}

#[test]
fn legacy_effect_source_samples_region_without_changing_original_or_ignoring_cancel() {
    let editor = editor_with_pattern(|x, y| 16 + 16 * x + 4 * y);
    let layers = editor.layers().unwrap();
    let output = crate::raster_source::compose_in_frames(
        layers,
        editor.raster_base_projection(),
        editor.annotation_frame(),
        || false,
    )
    .unwrap();
    // A 2-pixel source expanded to 8 uses quarter-pixel steps from x=1.625;
    // source rows map directly. Each step changes intensity by four.
    let expected: Vec<_> = (0..8)
        .flat_map(|y| (0..8).flat_map(move |x| [42 + 4 * (x + y); 3].into_iter().chain([255])))
        .collect();
    assert_eq!(&output[..], &expected);
    assert_eq!(&layers.base[..8], &[16, 16, 16, 255, 32, 32, 32, 255]);
    assert!(matches!(
        crate::raster_source::compose_in_frames(
            layers,
            editor.raster_base_projection(),
            editor.annotation_frame(),
            || true,
        ),
        Err(crate::blur::BlurError::Cancelled)
    ));
}

#[test]
fn legacy_erase_uses_document_brush_width_and_inverse_texture_mapping() {
    let editor = editor();
    let layers = editor.layers().unwrap();
    let erased = layers
        .erase_in_frames(
            crate::erase_layers::Mode::Content,
            &[Point { x: 4.0, y: 4.0 }],
            8.0,
            editor.raster_base_projection(),
            editor.annotation_frame(),
            || false,
        )
        .unwrap();
    assert_eq!(erased.base[(4 * 8 + 2) * 4 + 3], 0);
    assert_eq!(erased.base[(4 * 8) * 4 + 3], 255);
    assert_eq!(layers.base[(4 * 8 + 2) * 4 + 3], 255);
}

#[test]
fn legacy_reset_recomputes_blur_without_annotations_and_undo_restores_it_atomically() {
    let mut editor = editor();
    let image =
        crate::blur_image::BlurImage::with_strength(8, 8, [64, 64, 64, 255].repeat(64).into(), 2.0)
            .unwrap();
    editor.begin_blur(Point { x: 4.0, y: 4.0 }, image).unwrap();
    assert!(editor.commit());
    let before = editor.elements()[0].blur.clone().unwrap();
    let plan = editor.prepare_crop_refresh(None).unwrap().unwrap();
    assert!(plan.requires_effect_compute());
    let plan = plan.compute(|| false).unwrap();
    assert!(editor.commit_raster_refresh(plan).unwrap());
    assert!(editor.crop_view().is_none());
    let reset = editor.elements()[0].blur.as_ref().unwrap().clone();
    // Bypass crop composition: after reset the blur kernel receives the full base.
    let expected = crate::blur::region_precise(
        &editor.layers().unwrap().base,
        (8, 8),
        crate::blur::Region {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        },
        2.0,
        || false,
    )
    .unwrap();
    assert_ne!(&expected[..], &before.pixels()[..]);
    assert_eq!(&reset.pixels()[..], &expected[..]);
    assert!(editor.undo());
    assert!(editor.raster_base_projection().is_some());
    assert_eq!(
        editor.elements()[0].blur.as_ref().unwrap().pixels(),
        before.pixels()
    );
    assert!(editor.redo());
    assert!(editor.crop_view().is_none());
    assert!(editor.elements()[0]
        .blur
        .as_ref()
        .unwrap()
        .pixels()
        .same_storage(reset.pixels()));
}
