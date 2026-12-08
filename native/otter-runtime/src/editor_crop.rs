//! Cropping changes document views only, not source-coordinate annotations/pixels; history retains fixed-size views.
use super::*;
use crate::crop_geometry::{self, Crop, Rect};
#[path = "editor_canvas_reframe.rs"]
pub mod reframe;
#[path = "editor_crop_sampling.rs"]
pub mod sampling;
#[path = "editor_strip.rs"]
pub mod strip;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropView {
    pub frame: Rect,
    pub source: Crop,
    // Legacy contracts select natural-pixel regions and stretch nonuniformly; do not treat them as modern contain source frames.
    pub legacy_pixels: Option<Rect>,
    pub legacy_natural_size: Option<crate::crop_geometry::Size>,
}

impl Editor {
    pub fn crop_view(&self) -> Option<CropView> {
        self.crop
    }

    /// Source-coordinate frames shared by raster annotations, effects, and output; ordinary pixel documents retain default None mapping.
    pub fn annotation_frame(&self) -> Option<Rect> {
        self.crop
            .map(|view| view.source.rect)
            .or_else(|| self.full_logical_frame())
    }

    pub fn full_logical_frame(&self) -> Option<Rect> {
        self.logical_size.map(|size| Rect {
            x: 0.0,
            y: 0.0,
            width: size.width,
            height: size.height,
        })
    }

    /// Without cropping, image pixels map to initial logical source bounds; callers cannot use this interface to resample bases.
    pub fn visible_frame(&self) -> Option<Rect> {
        self.crop.map(|view| view.frame).or_else(|| {
            if let Some(size) = self.logical_size {
                return Some(Rect {
                    x: 0.0,
                    y: 0.0,
                    width: size.width,
                    height: size.height,
                });
            }
            self.raster.as_ref().map(|layers| Rect {
                x: 0.0,
                y: 0.0,
                width: layers.size.0 as f64,
                height: layers.size.1 as f64,
            })
        })
    }

    /// Selections use local coordinates within current visible bounds. Reject out-of-bounds selections rather than implicitly enlarging documents.
    pub fn crop_to(&mut self, selection: Rect) -> Result<bool, EditError> {
        let frame = self.visible_frame().ok_or(EditError::InvalidPoint)?;
        if selection.x < 0.0
            || selection.y < 0.0
            || selection.x + selection.width > frame.width
            || selection.y + selection.height > frame.height
        {
            return Err(EditError::InvalidPoint);
        }
        let change = crop_geometry::next(frame, self.crop.map(|view| view.source), selection)
            .map_err(|_| EditError::InvalidPoint)?;
        if self.draft.is_some()
            || (selection.x == 0.0
                && selection.y == 0.0
                && selection.width == frame.width
                && selection.height == frame.height)
        {
            return Ok(false);
        }
        let previous = self.crop.replace(CropView {
            frame: change.frame,
            source: change.crop.unwrap(),
            legacy_pixels: self.crop.and_then(|view| view.legacy_pixels),
            legacy_natural_size: self.crop.and_then(|view| view.legacy_natural_size),
        });
        self.retained_points -= self.history.record(Entry::cropped(previous));
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }

    pub fn reset_crop(&mut self) -> bool {
        if self.draft.is_some() || self.crop.is_none() {
            return false;
        }
        let previous = self.crop.take();
        self.retained_points -= self.history.record(Entry::cropped(previous));
        self.revision = self.revision.wrapping_add(1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }
    fn document() -> Editor {
        let mut editor = Editor::with_layers(crate::erase_layers::Layers {
            annotation_size: None,
            size: (64, 32),
            base: vec![255; 64 * 32 * 4].into(),
            annotations: None,
        })
        .unwrap();
        editor.begin(Tool::Brush, Point { x: 2.0, y: 2.0 }).unwrap();
        assert!(editor.commit());
        editor
    }
    #[test]
    fn repeated_crop_reset_and_history_preserve_outside_geometry_and_pixel_identity() {
        let mut editor = document();
        let original = editor.layers().unwrap().clone();
        let points = editor.elements()[0].points.as_ptr();
        let retained = editor.retained_points;
        assert!(editor.crop_to(rect(10.0, 5.0, 40.0, 20.0)).unwrap());
        let first = editor.crop_view();
        assert!(editor.crop_to(rect(5.0, 4.0, 20.0, 10.0)).unwrap());
        let second = editor.crop_view();
        assert_eq!(second.unwrap().source.rect, rect(15.0, 9.0, 20.0, 10.0));
        let snapshot = editor.export_snapshot();
        assert_eq!(snapshot.crop_view(), second);
        assert!(editor.reset_crop());
        assert_eq!(editor.visible_frame(), Some(rect(0.0, 0.0, 64.0, 32.0)));
        for expected in [second, first, None] {
            assert!(editor.undo());
            assert_eq!(editor.crop_view(), expected);
            assert_eq!(editor.elements()[0].points.as_ptr(), points);
            assert!(editor.layers().unwrap().same_storage(&original));
        }
        for expected in [first, second, None] {
            assert!(editor.redo());
            assert_eq!(editor.crop_view(), expected);
        }
        assert_eq!(editor.retained_points, retained);
        assert_eq!(snapshot.crop_view(), second);
        assert_eq!(editor.elements()[0].points[0], Point { x: 2.0, y: 2.0 });
    }
    #[test]
    fn invalid_noop_and_draft_preserve_redo() {
        let mut editor = document();
        editor.crop_to(rect(10.0, 5.0, 20.0, 10.0)).unwrap();
        editor.undo();
        let revision = editor.revision();
        for selection in [
            rect(-1.0, 0.0, 10.0, 10.0),
            rect(60.0, 0.0, 10.0, 10.0),
            rect(0.0, 0.0, 0.0, 10.0),
            rect(f64::NAN, 0.0, 10.0, 10.0),
        ] {
            assert!(editor.crop_to(selection).is_err());
        }
        assert!(!editor.crop_to(rect(0.0, 0.0, 64.0, 32.0)).unwrap());
        assert!(!editor.reset_crop());
        editor.begin(Tool::Brush, Point::default()).unwrap();
        assert!(!editor.crop_to(rect(1.0, 1.0, 10.0, 10.0)).unwrap());
        editor.cancel();
        assert_eq!(editor.revision(), revision);
        assert!(editor.redo());
    }
    #[test]
    fn crop_interleaves_with_style_and_raster_history() {
        let mut editor = document();
        let original = editor.layers().unwrap().clone();
        let style = editor.elements()[0].style();
        editor.crop_to(rect(5.0, 5.0, 20.0, 20.0)).unwrap();
        let crop = editor.crop_view();
        editor.restyle(0, style.with_color(Color(0, 0, 0)));
        let mut candidate = original.clone();
        candidate.base = vec![0; 64 * 32 * 4].into();
        editor
            .replace_layers(editor.revision(), &original, candidate)
            .unwrap();
        assert!(editor.undo());
        assert_eq!(editor.crop_view(), crop);
        assert!(editor.layers().unwrap().same_storage(&original));
        assert!(editor.undo());
        assert_eq!(editor.elements()[0].style(), style);
        assert_eq!(editor.crop_view(), crop);
        assert!(editor.undo());
        assert!(editor.crop_view().is_none());
    }

    fn strip(editor: &mut Editor, op: strip::StripOp) {
        let plan = editor
            .prepare_strip(op)
            .unwrap()
            .unwrap()
            .compute(|| false)
            .unwrap();
        assert!(editor.commit_strip(plan).unwrap());
    }

    #[test]
    fn strip_fractional_density_and_low_density_annotations_share_visible_frame() {
        use crate::{erase_layers::Layers, raster_strip::Axis};
        let base: Vec<u8> = (0..128).flat_map(|i| [i % 16, i / 16, 0, 255]).collect();
        let mut editor = Editor::with_layers(Layers {
            size: (16, 8),
            base: base.into(),
            annotations: Some([20, 40, 60, 255].repeat(4).into()),
            annotation_size: Some((2, 2)),
        })
        .unwrap();
        editor.logical_size = Some(crate::crop_geometry::Size {
            width: 8.0,
            height: 4.0,
        });
        editor
            .begin(Tool::Rectangle, Point { x: 2.25, y: 0.5 })
            .unwrap();
        editor.extend(Point { x: 5.25, y: 3.5 }).unwrap();
        assert!(editor.commit());
        assert!(editor.crop_to(rect(2.25, 0.5, 4.5, 3.5)).unwrap());
        let view = editor.strip_view().unwrap();
        let expected = crate::raster_projection::project_region(
            &editor.layers().unwrap().base,
            (16, 8),
            view.size,
            view.base,
            || false,
        )
        .unwrap();
        let original = editor.layers().unwrap().clone();
        let crop = editor.crop_view();
        strip(
            &mut editor,
            strip::StripOp::Cut {
                axis: Axis::Horizontal,
                start: 1,
                end: 3,
                seam_hint: false,
            },
        );
        assert_eq!(editor.layers().unwrap().size, (5, 2));
        assert_eq!(&editor.layers().unwrap().base[..20], &expected[..20]);
        assert_eq!(
            &editor.layers().unwrap().annotations.as_ref().unwrap()[..4],
            &[20, 40, 60, 255]
        );
        assert_eq!(editor.elements()[0].points[0], Point::default());
        let retained = editor.retained_points;
        for _ in 0..3 {
            assert!(editor.undo());
            assert!(editor.layers().unwrap().same_storage(&original));
            assert_eq!(editor.crop_view(), crop);
            assert!(editor.redo());
            assert_eq!(editor.retained_points, retained);
        }
        assert!(editor.undo());
        editor.begin(Tool::Brush, Point::default()).unwrap();
        assert!(editor.commit());
        assert!(!editor.redo());
        assert_eq!(editor.retained_points, 3);
    }

    #[test]
    fn strip_world_effect_quad_half_open_boundary_and_brush_gap_do_not_lose_geometry() {
        use crate::raster_strip::Axis;
        let mut editor = Editor::with_layers(crate::erase_layers::Layers {
            size: (64, 64),
            base: vec![255; 64 * 64 * 4].into(),
            annotations: None,
            annotation_size: None,
        })
        .unwrap();
        editor
            .begin(Tool::Mosaic, Point { x: 20.0, y: 28.0 })
            .unwrap();
        editor.mark_effect_rect().unwrap();
        editor.extend(Point { x: 40.0, y: 32.0 }).unwrap();
        assert!(editor.commit());
        assert!(editor.rotate(0, 90.0).unwrap());
        editor.begin(Tool::Line, Point { x: 5.0, y: 34.0 }).unwrap();
        editor.extend(Point { x: 15.0, y: 34.0 }).unwrap();
        assert!(editor.commit());
        strip(
            &mut editor,
            strip::StripOp::Cut {
                axis: Axis::Horizontal,
                start: 26,
                end: 34,
                seam_hint: false,
            },
        );
        assert_eq!(editor.elements().len(), 2);
        assert!(super::super::effect_rect::valid(
            &editor.elements()[0].points
        ));
        assert_eq!(editor.elements()[0].rotation, 0.0);
        assert_eq!(editor.elements()[1].points[0].y, 26.0);
        editor
            .begin(Tool::Brush, Point { x: 10.0, y: 10.0 })
            .unwrap();
        editor.extend(Point { x: 10.0, y: 26.0 }).unwrap();
        assert!(editor.commit());
        let before = editor.elements().last().unwrap().points.clone();
        strip(
            &mut editor,
            strip::StripOp::Insert {
                axis: Axis::Horizontal,
                split: 18,
                delta: 6,
                fill: strip::StripFill::Transparent,
            },
        );
        let after = &editor.elements().last().unwrap().points;
        assert_eq!(after.len(), before.len());
        for (a, b) in after.iter().zip(before) {
            assert_eq!((a.x, a.y), (b.x, b.y + 6.0));
        }
    }

    #[test]
    fn strip_lens_sources_remain_world_anchored_for_zero_and_rotated_offsets() {
        use crate::{raster_strip::Axis, rotation};
        for angle in [0.0, 90.0] {
            let mut editor = document();
            editor
                .begin(Tool::Magnifier, Point { x: 20.0, y: 10.0 })
                .unwrap();
            editor.extend(Point { x: 40.0, y: 30.0 }).unwrap();
            assert!(editor.commit());
            if angle != 0.0 {
                editor
                    .move_lens_handle(1, 0, Point { x: 40.0, y: 20.0 })
                    .unwrap();
                editor.rotate(1, angle).unwrap();
            }
            let stroke = &editor.elements()[1];
            let [source, center] = stroke.lens_handles().unwrap();
            let source = rotation::rotate(source, center, angle);
            strip(
                &mut editor,
                strip::StripOp::Insert {
                    axis: Axis::Horizontal,
                    split: 20,
                    delta: 6,
                    fill: strip::StripFill::Transparent,
                },
            );
            let [next, center] = editor.elements()[1].lens_handles().unwrap();
            let next = rotation::rotate(next, center, angle);
            assert!((next.x - source.x).abs() < 0.001);
            assert!((next.y - source.y - 6.0).abs() < 0.001);
        }
    }

    #[test]
    fn strip_raster_annotations_fill_the_visible_crop_instead_of_cropping_twice() {
        use crate::{erase_layers::Layers, raster_strip::Axis};
        let ann: Vec<u8> = (0..64)
            .flat_map(|i| {
                if i % 8 < 4 {
                    [0, 0, 255, 255]
                } else {
                    [0, 255, 0, 255]
                }
            })
            .collect();
        let mut editor = Editor::with_layers(Layers {
            size: (8, 8),
            base: vec![255; 256].into(),
            annotations: Some(ann.into()),
            annotation_size: None,
        })
        .unwrap();
        editor.crop_to(rect(4.0, 0.0, 4.0, 8.0)).unwrap();
        strip(
            &mut editor,
            strip::StripOp::Cut {
                axis: Axis::Vertical,
                start: 1,
                end: 3,
                seam_hint: false,
            },
        );
        let ann = editor.layers().unwrap().annotations.as_ref().unwrap();
        assert_eq!(&ann[..8], &[0, 0, 255, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn strip_invalid_premultiplied_fill_is_atomic_and_blur_preview_is_bounded_and_shared() {
        use crate::{blur_image::BlurImage, raster_strip::Axis};
        let mut editor = document();
        let original = editor.layers().unwrap().clone();
        let revision = editor.revision();
        let plan = editor
            .prepare_strip(strip::StripOp::Insert {
                axis: Axis::Horizontal,
                split: 10,
                delta: 4,
                fill: strip::StripFill::Solid([255, 0, 0, 0]),
            })
            .unwrap()
            .unwrap();
        assert!(matches!(
            plan.compute(|| false),
            Err(crate::blur::BlurError::InvalidInput)
        ));
        assert_eq!(editor.revision(), revision);
        assert!(editor.layers().unwrap().same_storage(&original));
        let blur =
            BlurImage::with_strength(1024, 2048, vec![128; 1024 * 2048 * 4].into(), 2.5).unwrap();
        for x in [4.0, 20.0] {
            editor
                .begin_blur(Point { x, y: 4.0 }, blur.clone())
                .unwrap();
            editor
                .extend(Point {
                    x: x + 8.0,
                    y: 20.0,
                })
                .unwrap();
            assert!(editor.commit());
        }
        let preview = editor.strip_preview_snapshot().unwrap();
        let first = preview.elements()[1].blur.as_ref().unwrap();
        let second = preview.elements()[2].blur.as_ref().unwrap();
        assert!(first.width() <= 720 && first.height() <= 1120);
        assert!(first.pixels().same_storage(second.pixels()));
        assert_eq!(first.frame(), blur.frame());
        assert_eq!(first.strength(), 2.5);
        assert_eq!(editor.elements()[1].blur.as_ref().unwrap().height(), 2048);
    }

    #[test]
    fn strip_serial_circle_radius_is_fixed_while_tip_tracks_independently() {
        use crate::raster_strip::Axis;
        let mut editor = document();
        let index = editor.elements().len();
        assert!(editor
            .begin_serial(Point { x: 20.0, y: 10.0 }, 8.0, "Segoe UI", None)
            .unwrap());
        editor.extend(Point { x: 40.0, y: 28.0 }).unwrap();
        assert!(editor.commit());
        let original = editor.elements()[index].clone();
        assert_eq!(
            original.serial_handles().unwrap()[1],
            Point { x: 40.0, y: 28.0 }
        );
        strip(
            &mut editor,
            strip::StripOp::Insert {
                axis: Axis::Horizontal,
                split: 20,
                delta: 6,
                fill: strip::StripFill::Transparent,
            },
        );
        let badge = &editor.elements()[index];
        assert_eq!(badge.points, original.points);
        assert_eq!(
            badge.serial_handles().unwrap()[1],
            Point { x: 40.0, y: 34.0 }
        );
        assert!(editor.undo());
        assert_eq!(
            editor.elements()[index].serial_arrow_tip,
            original.serial_arrow_tip
        );
    }
}
