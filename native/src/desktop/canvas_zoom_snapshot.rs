//! Zoom previews own independent software targets and reuse official Canvas drawing; never replace host GPU resources or documents.
use super::*;

#[cfg(test)]
thread_local! { static BUILT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }

impl Canvas {
    #[cfg(test)]
    pub(in crate::desktop) fn take_zoom_snapshot_count() -> u32 {
        BUILT.take()
    }
    pub(in crate::desktop) fn zoom_snapshot(
        &self,
        frame: Option<&crate::desktop::display_frame::Frame>,
    ) -> Result<Option<Self>> {
        let (image, editor) = match crate::desktop::display_snapshot::capture(self, frame) {
            Some((image, editor)) => (Some(image), editor),
            None if frame.is_none() && self.image.is_none() && self.editor.draft().is_none() => {
                (None, self.editor.export_snapshot())
            }
            None => return Ok(None),
        };
        let mut copy = Self::new_zoom_preview()?;
        copy.image = image;
        copy.editor = editor;
        copy.pinned = true;
        copy.software_renderer = true;
        copy.viewport = self.viewport;
        copy.pixel_view = self.pixel_view;
        copy.window_opacity = self.window_opacity;
        copy.frame_style = self.frame_style;
        copy.crop_mode = self.crop_mode;
        copy.crop_strip = self.crop_strip;
        copy.extension_views = self
            .extension_views
            .as_ref()
            .and_then(|views| views.rebind(self, &copy, frame));
        copy.translation = self
            .translation
            .as_ref()
            .and_then(|layer| layer.rebind(self, &copy, frame));
        copy.tool = self.tool;
        if frame.is_none() {
            copy.ruler.list.bind(&copy.editor);
            copy.ruler.list.marks = self.ruler.list.marks.clone();
            copy.ruler.list.visibility = self.ruler.list.visibility;
            copy.ruler.enabled = self.ruler.enabled;
            copy.ruler.presentation = self.ruler.presentation;
            copy.selected = self.selected;
            copy.multi_selection = self.multi_selection.clone();
            copy.transform_own = self.transform_own;
        }
        if let Some(minified) = &self.minified {
            let (views, size) = minified.geometry();
            copy.minified = Some(minified::Presentation::restored(
                minified.image().cloned(),
                views,
                size,
                &copy.editor,
            )?);
        }
        #[cfg(test)]
        BUILT.set(BUILT.get() + 1);
        Ok(Some(copy))
    }
}

#[test]
fn preview_isolates_uploads_but_shares_pixels_and_keeps_redactions() {
    let _apt = crate::desktop::Apartment::new().unwrap();
    let mut source = crate::desktop::edit_properties::redaction_output_tests::fixture(true);
    source.select_tool(Tool::Pan);
    source.selected = None;
    source.viewport.scale = 1.;
    let host = Canvas::new(None).unwrap();
    assert_eq!(source.factory, host.factory);
    let mut preview = source.zoom_snapshot(None).unwrap().unwrap();
    assert_ne!(source.factory, preview.factory);
    assert_eq!(Canvas::new(None).unwrap().factory, host.factory);
    let owner = std::rc::Rc::downgrade(&preview._shared_factory);
    assert!(preview
        .image
        .as_ref()
        .unwrap()
        .pixels
        .same_storage(&source.image.as_ref().unwrap().pixels));
    preview.paint(HWND::default(), 64, 64, 96).unwrap();
    drop(preview.take_submission(false).unwrap());
    let output = preview.target.as_ref().unwrap().surface.readback_for_test();
    let at = |x: usize| &output.bytes[(20 * 64 + x) * 4..(20 * 64 + x + 1) * 4];
    assert_eq!(at(20), [64, 64, 64, 255]);
    assert_eq!(at(45), [31, 77, 95, 255]);
    drop(preview);
    assert!(owner.upgrade().is_none());
}

#[test]
fn bordered_preview_matches_two_dib_pixels_after_dpi_resize_and_opacity_changes() {
    use crate::desktop::ruler_surface::Strip;
    let _apt = crate::desktop::Apartment::new().unwrap();
    let mut source = crate::desktop::edit_properties::redaction_output_tests::fixture(true);
    source.select_tool(Tool::Pan);
    source.selected = None;
    source.viewport.origin = Point { x: 3., y: 1. };
    source.viewport.scale = 1.;
    let mut original = source.zoom_snapshot(None).unwrap().unwrap();
    let mut candidate = source.zoom_snapshot(None).unwrap().unwrap();
    for (width, height, dpi, border, opacity, direct) in [
        (73, 69, 96, true, 1.0, true),
        (73, 69, 96, true, 0.999, true),
        (111, 97, 144, true, 1.0, true),
        (111, 97, 144, true, 0.5, false),
        (111, 97, 144, true, 1.0, true),
        (111, 97, 144, false, 1.0, false),
        (73, 69, 96, true, 1.0, true),
    ] {
        let padding = if border {
            crate::desktop::pin_border_style::width(dpi)
        } else {
            0
        };
        let draw = |canvas: &mut Canvas, inset| {
            canvas.window_opacity = opacity;
            canvas
                .paint_presentation(
                    HWND::default(),
                    width,
                    height,
                    dpi,
                    None,
                    None,
                    None,
                    false,
                    (inset, crate::desktop::pin_border_style::Accent::Editing),
                )
                .unwrap();
            canvas
                .take_submission(false)
                .unwrap()
                .prepare_preview(padding, border)
                .unwrap()
        };
        let baseline = draw(&mut original, 0);
        let frame = draw(&mut candidate, padding);
        assert!(!baseline.directly_framed());
        assert_eq!(frame.directly_framed(), direct);
        let pixels = frame.fixture_pixels();
        if border {
            use crate::desktop::pin_border_style::{alpha, Accent};
            let inner = Accent::Editing.rings(alpha(opacity), padding).2;
            assert_eq!(
                pixels[((height / 2 + padding) * (width + 2 * padding) + padding - 1) as usize],
                inner
            );
        }
        assert_eq!(
            pixels,
            baseline.fixture_pixels(),
            "{width}x{height} dpi={dpi} opacity={opacity}"
        );
        if dpi == 96 && opacity == 1.0 {
            let at = |x: u32, y: u32| {
                pixels[((y + padding) * (width + 2 * padding) + x + padding) as usize]
            };
            assert_eq!(at(0, 0), [0; 4]);
            assert_eq!(at(20, 20), [64, 64, 64, 255]);
            assert_eq!(at(45, 20), [31, 77, 95, 255]);
        }
        let read = |c: &Canvas| c.target.as_ref().unwrap().surface.readback_for_test();
        let actual = read(&candidate);
        assert_eq!(actual.size, [width, height]);
        assert_eq!(actual.bytes, read(&original).bytes);
        for strip in [
            Strip {
                x: 0,
                y: 20,
                w: width,
                h: 1,
            },
            Strip {
                x: 20,
                y: 0,
                w: 1,
                h: height,
            },
        ] {
            assert_eq!(
                candidate.ruler_strip(strip).unwrap().pixels,
                original.ruler_strip(strip).unwrap().pixels
            );
        }
        assert!(candidate
            .ruler_strip(Strip {
                x: width,
                y: 0,
                w: 1,
                h: 1
            })
            .is_err());
    }
}
