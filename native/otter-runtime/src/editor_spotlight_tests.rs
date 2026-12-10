//! Unit tests for SpotlightState boundaries, zero-copy Undo/Redo, silent hydration, and raster refresh sync.
use super::*;
use crate::{
    blur::{self, Region},
    blur_image::BlurImage,
    editor::crop::strip::{StripFill, StripOp},
    erase_layers::Layers,
    pixels::Pixels,
    raster_flip::Axis as FlipAxis,
    raster_reframe::IntRect,
    raster_rotate90::Turn90,
    raster_strip::Axis as StripAxis,
    viewport::Point,
};

fn make_editor(width: u32, height: u32) -> Editor {
    let mut bytes = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let idx = (y as usize * width as usize + x as usize) * 4;
            let hi = ((x + y) & 1) == 0;
            let px = if hi {
                [240, 60, 40, 255]
            } else {
                [30, 210, 220, 255]
            };
            bytes[idx..idx + 4].copy_from_slice(&px);
        }
    }
    let layers = Layers {
        size: (width, height),
        base: Pixels::from(bytes),
        annotation_size: None,
        annotations: None,
    };
    let mut editor = Editor::with_layers(layers).unwrap();
    editor
        .begin(Tool::SpotRect, Point { x: 4.0, y: 4.0 })
        .unwrap();
    editor.extend(Point { x: 12.0, y: 12.0 }).unwrap();
    assert!(editor.commit());
    editor
}

fn make_blur(editor: &Editor, sigma: u8) -> BlurImage {
    let layers = editor.layers().unwrap();
    let area = Region {
        x: 0,
        y: 0,
        width: layers.size.0,
        height: layers.size.1,
    };
    let pixels = blur::region(&layers.base, layers.size, area, sigma, || false).unwrap();
    BlurImage::new(layers.size.0, layers.size.1, pixels, sigma).unwrap()
}

#[test]
fn spotlight_percent_and_blur_validate_boundaries_and_share_pixels_across_undo_redo() {
    let mut editor = make_editor(24, 18);
    assert_eq!(editor.spotlight_percent(), 60);
    assert_eq!(editor.spotlight_blur_px(), 0);
    assert!(editor.spotlight_blur_image().is_none());

    assert!(editor.set_spotlight_percent(0).is_ok());
    assert_eq!(editor.spotlight_percent(), 0);
    assert!(editor.set_spotlight_percent(90).is_ok());
    assert_eq!(editor.spotlight_percent(), 90);
    assert_eq!(
        editor.set_spotlight_percent(91),
        Err(EditError::InvalidPoint)
    );

    let blur12 = make_blur(&editor, 12);
    let blur24 = make_blur(&editor, 24);
    assert_eq!(
        editor.set_spotlight_blur(49, Some(blur12.clone())),
        Err(EditError::InvalidPoint)
    );
    assert_eq!(
        editor.set_spotlight_blur(12, None),
        Err(EditError::InvalidPoint)
    );
    assert_eq!(
        editor.set_spotlight_blur(0, Some(blur12.clone())),
        Err(EditError::InvalidPoint)
    );
    assert_eq!(
        editor.set_spotlight_blur(12, Some(blur24.clone())),
        Err(EditError::InvalidPoint)
    );

    assert!(editor.set_spotlight_blur(12, Some(blur12.clone())).unwrap());
    assert_eq!(editor.spotlight_blur_px(), 12);
    assert!(editor
        .spotlight_blur_image()
        .unwrap()
        .pixels()
        .same_storage(blur12.pixels()));

    assert!(editor.set_spotlight_blur(24, Some(blur24.clone())).unwrap());
    assert_eq!(editor.spotlight_blur_px(), 24);
    assert!(editor.undo());
    assert_eq!(editor.spotlight_blur_px(), 12);
    assert!(editor
        .spotlight_blur_image()
        .unwrap()
        .pixels()
        .same_storage(blur12.pixels()));
    assert!(editor.redo());
    assert_eq!(editor.spotlight_blur_px(), 24);
    assert!(editor
        .spotlight_blur_image()
        .unwrap()
        .pixels()
        .same_storage(blur24.pixels()));

    assert!(editor.set_spotlight_blur(0, None).unwrap());
    assert_eq!(editor.spotlight_blur_px(), 0);
    assert!(editor.spotlight_blur_image().is_none());
    assert!(editor.undo());
    assert_eq!(editor.spotlight_blur_px(), 24);
    assert!(editor
        .spotlight_blur_image()
        .unwrap()
        .pixels()
        .same_storage(blur24.pixels()));
}

#[test]
fn hydrate_spotlight_blur_attaches_without_recording_undo_or_advancing_revision() {
    let editor = make_editor(20, 20);
    let base = editor.layers().unwrap().clone();
    let mut restored = Editor::with_layers(base).unwrap();
    restored.restore_spotlight_percent(0).unwrap();
    restored.restore_spotlight_blur_px(16).unwrap();
    assert_eq!(restored.spotlight_percent(), 0);
    assert_eq!(restored.spotlight_blur_px(), 16);
    assert!(restored.spotlight_blur_image().is_none());
    assert_eq!(restored.revision(), 0);

    let wrong = make_blur(&restored, 8);
    assert_eq!(
        restored.hydrate_spotlight_blur(wrong),
        Err(EditError::InvalidPoint)
    );
    let right = make_blur(&restored, 16);
    assert!(restored.hydrate_spotlight_blur(right.clone()).unwrap());
    assert_eq!(restored.revision(), 0);
    assert!(!restored.undo());
    assert!(restored
        .spotlight_blur_image()
        .unwrap()
        .pixels()
        .same_storage(right.pixels()));
    assert!(!restored.hydrate_spotlight_blur(right).unwrap());
}

#[test]
fn raster_mutations_recompute_spotlight_blur_and_undo_restores_previous_snapshot() {
    let mut editor = make_editor(24, 16);
    let initial = make_blur(&editor, 6);
    assert!(editor.set_spotlight_blur(6, Some(initial.clone())).unwrap());

    let flipped = editor
        .prepare_flip(FlipAxis::Horizontal, |_| unreachable!())
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    assert!(editor.commit_raster_refresh(flipped).unwrap());
    let after_flip = editor.spotlight_blur_image().unwrap().clone();
    assert!(!after_flip.pixels().same_storage(initial.pixels()));
    assert!(editor.undo());
    assert!(editor
        .spotlight_blur_image()
        .unwrap()
        .pixels()
        .same_storage(initial.pixels()));
    assert!(editor.redo());
    assert!(editor
        .spotlight_blur_image()
        .unwrap()
        .pixels()
        .same_storage(after_flip.pixels()));

    let rotated = editor
        .prepare_rotate90(Turn90::Clockwise, |_| unreachable!())
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    assert!(editor.commit_rotate90(rotated).unwrap());
    let rot_img = editor.spotlight_blur_image().unwrap().clone();
    assert_eq!((rot_img.width(), rot_img.height()), (16, 24));
    assert!(editor.undo());
    assert_eq!(
        (
            editor.spotlight_blur_image().unwrap().width(),
            editor.spotlight_blur_image().unwrap().height()
        ),
        (24, 16)
    );

    let stripped = editor
        .prepare_strip(StripOp::Insert {
            axis: StripAxis::Vertical,
            split: 12,
            delta: 4,
            fill: StripFill::Sampled,
        })
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    assert!(editor.commit_strip(stripped).unwrap());
    assert_eq!(editor.spotlight_blur_image().unwrap().width(), 28);

    let reframed = editor
        .prepare_reframe(
            IntRect {
                left: -2,
                top: 0,
                right: 30,
                bottom: 18,
            },
            StripFill::Sampled,
        )
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    assert!(editor.commit_reframe(reframed).unwrap());
    assert_eq!(
        (
            editor.spotlight_blur_image().unwrap().width(),
            editor.spotlight_blur_image().unwrap().height()
        ),
        (32, 18)
    );
}
