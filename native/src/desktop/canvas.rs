//! Window-private D2D resources; draw only in WM_PAINT and discard GPU resources after device loss.
use super::image::Image;
use super::render_surface::RenderSurface;
use crate::editor::{Editor, Tool};
use crate::viewport::{Point, Viewport};
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "canvas_cpu_recovery_tests.rs"]
mod cpu_recovery_tests;
#[path = "canvas_creation_admission.rs"]
mod creation_admission;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "canvas_d3d12_tests.rs"]
mod d3d12_tests;
#[cfg(test)]
#[path = "canvas_gpu_reselect_tests.rs"]
mod gpu_reselect_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "canvas_manual_render_tests.rs"]
mod manual_render_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "canvas_recovery_window_tests.rs"]
mod recovery_window_tests;
#[path = "canvas_render_recovery.rs"]
mod render_recovery;
pub(in crate::desktop) use render_recovery::Destination as RenderChoice;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "extension_visuals_tests.rs"]
mod extension_visuals_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "canvas_frame_style_tests.rs"]
mod frame_style_tests;
#[path = "canvas_submission.rs"]
mod submission;
#[path = "canvas_target.rs"]
mod target;
#[path = "canvas_zoom_snapshot.rs"]
mod zoom_snapshot;
pub(in crate::desktop) use submission::Pending;
#[cfg(test)]
#[path = "canvas_software_tests.rs"]
mod software_tests;
use windows::{
    core::Result,
    Win32::{
        Foundation::HWND,
        Graphics::Direct2D::{Common::*, *},
    },
};
#[path = "canvas_capture_source.rs"]
mod capture;
#[path = "canvas_display.rs"]
mod display;
#[path = "canvas_image_wipe.rs"]
mod image_wipe;
#[cfg(test)]
#[path = "canvas_long_raster_tests.rs"]
mod long_raster_tests;
#[path = "canvas_minified.rs"]
pub(super) mod minified;
#[path = "canvas_minified_source.rs"]
pub(super) mod minified_source;
#[path = "canvas_overlays.rs"]
mod overlays;
#[path = "canvas_raster.rs"]
mod raster;
pub use capture::CaptureSource;

struct Target {
    identity: std::rc::Rc<()>,
    effects: super::effect_cache::Cache,
    translation_effects: Option<(
        super::translation_export_bake::Frozen,
        crate::editor::DocumentStamp,
        Option<Editor>,
    )>,
    brush: ID2D1SolidColorBrush,
    raster: raster::Resources,
    image_wipe: image_wipe::Resources,
    surface: RenderSurface,
}

pub struct Canvas {
    pub(super) pixel_view: otter_core::pin_pixel_view::PixelViewConfig,
    pub(super) pixel_hover: super::pin_pixel_hover::Hud,
    pub(super) palette_spotlight: Option<std::rc::Rc<super::pin_palette_spotlight::Mask>>,
    pub(super) display_waiting: bool,
    pub(super) live_pin: bool,
    target: Option<Target>,
    creation_admission: creation_admission::Admission,
    recovery: render_recovery::Recovery,
    // Stay on the compatibility path after creation/runtime fallback; ordinary redraw/minimize must not reprobe the failed primary backend.
    primary: super::render_surface::Primary,
    compatibility_renderer: bool,
    #[cfg(test)]
    pub(in crate::desktop) software_renderer: bool,
    #[cfg(not(test))]
    software_renderer: bool,
    pub(super) factory: ID2D1Factory,
    _shared_factory: std::rc::Rc<ID2D1Factory>,
    pub image: Option<Image>,
    capture_source: Option<(crate::editor::DocumentStamp, CaptureSource)>,
    live_naming: Option<(
        crate::editor::DocumentStamp,
        super::capture_window_meta::Meta,
    )>,
    pub(super) blur_ready: Option<(
        crate::erase_layers::Layers,
        crate::blur_image::BlurImage,
        Option<crate::crop_geometry::Rect>,
        Option<crate::image_projection::Projection>,
    )>,
    pub(super) preset_blur: Option<super::edit_properties::preset_selection::Pending>,
    pub viewport: Viewport,
    pub(super) ruler: super::pixel_ruler_hud::Hud,
    pub(super) callout_drag: Option<super::text_input::callout::Drag>,
    pub(super) text_box_drag: Option<super::text_input::box_drag::Drag>,
    pub(super) inline_callout: Option<crate::editor::Stroke>,
    pub(super) client_size: Option<Point>,
    pub(super) crop_mode: bool,
    pub(super) crop_strip: super::edit_properties::crop::Options,
    pub(super) crop_pending: Option<super::crop_apply::Pending>,
    pub(super) applied_crop: Option<crate::crop_geometry::Rect>,
    pub(super) applied_base: Option<(
        crate::pixels::Pixels,
        (u32, u32),
        crate::crop_geometry::Rect,
    )>,
    pub(super) crop_geometry: super::crop_window::History,
    pub(super) crop_drag: Option<super::crop_input::Drag>,
    pub(super) crop_reframe_delta: Option<(i32, i32)>,
    pub drag: Option<Point>,
    pub(super) draft_pointer: Option<Point>,
    pub(super) redaction_snap: Option<super::edit_mode::redaction_snap::Gesture>,
    pub(super) highlighter_snap: Option<super::edit_mode::highlighter_snap::Gesture>,
    pub(super) motion_epoch: std::time::Instant,
    pub(super) message_clock: crate::message_clock::MessageClock,
    pub(super) last_pointer_time: f64,
    pub(super) path_drag: Option<super::path_handles::Drag>,
    pub(super) erase_gesture: Option<crate::erase_job::Request>,
    pub(super) erase_pending: Option<crate::erase_job::Request>,
    pub(super) erase_display: Option<crate::erase_job::Request>,
    pub(super) erase_annotations_only: bool,
    pub paints: u32,
    /// Count only newly submitted frames through the local full-image path, not zero-size, external-display, or thumbnail operations as received presentation.
    pub(super) confirmed_paints: u64,
    pub editor: Editor,
    pub tool: Tool,
    pub(super) selection_enabled: bool,
    pub pinned: bool,
    pub(super) window_opacity: f32,
    /// Baseline opacityNormal: output affects only the base image, not the opacity used by minified presentation.
    pub(super) normal_opacity: f32,
    pub(super) show_lock_marks: bool,
    pub(super) source_link_color: Option<u32>,
    pub(super) frame_style: crate::pin_frame_style::Style,
    pub(super) extension_views: Option<super::extension_visuals::Bound>,
    pub(super) translation: Option<super::translation_layer::Layer>,
    pub(super) translation_preparing: bool,
    pub(super) minified: Option<minified::Presentation>,
    pub(super) minified_source: Option<minified_source::Source>,
    pub(super) minified_opacity: f32,
    pub(super) minified_restore: Option<crate::minified_transition::Transition>,
    pub(super) selected: Option<(usize, u64)>,
    pub(super) multi_selection: Option<(Vec<usize>, u64)>,
    pub(super) transform_own: bool,
    pub(super) move_axis: super::transform_mode::MoveAxis,
    pub(super) rotation_axis: crate::transform_gesture::Axis,
    pub(super) scale_axis: crate::transform_gesture::Axis,
    pub(super) rotation_drag: Option<super::rotation_handle::Drag>,
    pub(super) scale_drag: Option<super::scale_handle::Drag>,
    pub(super) opacity_drag: Option<super::opacity_handle::Drag>,
    pub(super) layer_tree_edit: bool,
    pub(super) layer_canvas_drag: Option<super::pin_layer_canvas_drag::Gesture>,
    pub(super) layer_preview: Option<Box<super::application::pin_layer_actions::preview::Scene>>,
    pub(super) layer_edit_pending: Option<(u64, otter_runtime::pin_layers::Edit)>,
    pub(super) scale_pending: Option<crate::editor::ResizePlan>,
    pub(super) scale_display_revision: Option<u64>,
    pub(super) selection_drag: Option<(Point, Point)>,
    pub(super) marquee: Option<super::marquee::Marquee>,
    pub(super) selection_effect_preview: Option<crate::editor::Stroke>,
    pub(super) inline_text_hidden: Option<usize>,
    pub(super) group_preview: Vec<(usize, crate::editor::Stroke)>,
    pub(super) group_translation: Option<super::multi_selection::GroupTranslation>,
    pub(super) tool_profiles: crate::tool_profiles::ToolProfiles,
    pub(super) tool_profile_revision: u64,
}

#[path = "canvas_document.rs"]
mod document;

impl Canvas {
    #[cfg(test)]
    pub fn paint(&mut self, hwnd: HWND, width: u32, height: u32, dpi: u32) -> Result<()> {
        self.paint_display(hwnd, width, height, dpi, None)
    }

    pub(super) fn paint_display(
        &mut self,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: u32,
        frame: Option<&super::display_frame::Frame>,
    ) -> Result<()> {
        self.paint_presentation(hwnd, width, height, dpi, frame, None, None, false, 0)
    }

    pub(super) fn paint_presentation(
        &mut self,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: u32,
        frame: Option<&super::display_frame::Frame>,
        wipe: Option<(&[Image; 2], super::pin_image_wipe::Divider)>,
        animation: Option<&super::pin_anim_hud_paint::Hud>,
        translation_interactive: bool,
        preview_padding: u32,
    ) -> Result<()> {
        self.ensure_render_admitted()?;
        if frame.is_none() {
            self.validate_scale_display();
            self.discard_stale_group_translation();
            self.sync_raster_source();
        }
        if width == 0 || height == 0 {
            return Ok(());
        }
        self.client_size = Some(super::transform_handle_layout::logical_size(
            width, height, dpi,
        ));
        if self.minified.is_none() {
            if let Some(views) = &self.extension_views {
                let size = self.client_size.unwrap();
                views.resize(self, frame, [size.x, size.y])?;
            }
        }
        // COM objects stay on the message thread; the pixel Vec outlives the synchronous CreateBitmap call.
        unsafe {
            let size = D2D_SIZE_U { width, height };
            self.ensure_target(hwnd, size, dpi, preview_padding)?;
            let translation = if animation.is_none() {
                super::translation_layer::visible(self, None)
            } else {
                None
            };
            let translation_hud = self.translation.as_ref().is_some_and(|layer| {
                animation.is_none() && !self.crop_mode && layer.current(self, None)
            });
            let resources = self.target.as_mut().unwrap();
            resources.raster.pixel_view = if self.pinned {
                self.pixel_view
            } else {
                Default::default()
            };
            resources.surface.set_opacity(self.window_opacity)?;
            if let Some((images, split)) = wipe {
                return self.draw_image_wipe(size, dpi, images, split);
            }
            resources.image_wipe = Default::default();
            if self.display_waiting || frame.is_some_and(|f| !f.current_producer()) {
                return self.draw_waiting_display(size);
            }
            if let Some(frame) = frame {
                if self.minified.is_some() {
                    return self.draw_minified_display(frame, size, dpi);
                }
                return self.draw_display(frame, size, dpi);
            }
            if self.minified.is_some() {
                return self.draw_minified(size, dpi);
            }
            let selected = self.selected_index();
            let (rotation, scale, opacity) = super::transform_handle_layout::all_positions(self);
            let handles = overlays::Handles {
                rotation,
                scale,
                opacity,
                opacity_level: super::pin_layer_canvas_drag::active_layer_opacity(self)
                    .unwrap_or_else(|| self.selected_opacity_level()),
                layer_bounds: super::pin_layer_canvas_drag::active_layer_preview_bounds(self),
            };
            let group = self
                .multi_selection
                .as_ref()
                .filter(|_| {
                    self.selected_group()
                        .is_some_and(|indices| indices.len() > 1)
                })
                .map(|(indices, _)| indices);
            let preview = if self.selection_effect_preview.is_some() {
                None
            } else {
                selected.zip(self.selection_drag.map(|(_, offset)| offset))
            };
            let scene = self
                .layer_preview
                .as_deref()
                .filter(|s| s.stamp.matches(&self.editor));
            let painted = scene.map_or(&self.editor, |s| &s.editor);
            let resources = self.target.as_mut().unwrap();
            resources.surface.resize(size)?;
            resources.sync_local(
                painted,
                self.image.as_ref(),
                translation.as_ref(),
                translation_hud,
                animation.is_some(),
            )?;
            let translation_effects = translation
                .as_ref()
                .and_then(|_| resources.translation_effects.as_ref()?.2.as_ref());
            resources
                .surface
                .resource_target()
                .SetDpi(dpi as f32, dpi as f32);
            let mut lens = None;
            let confirmed = resources.surface.draw(|target| {
                super::annotations::magnifier::scene(
                    &mut lens,
                    target,
                    painted.has_lens(),
                    true,
                    crate::pixels::reserve,
                    |target, pass| {
                        let background = if self.pinned || pass.lower() {
                            D2D1_COLOR_F::default()
                        } else {
                            D2D1_COLOR_F {
                                r: 0.07,
                                g: 0.08,
                                b: 0.08,
                                a: 1.0,
                            }
                        };
                        target.Clear(Some(&background));
                        let frame =
                            super::frame_style_draw::Frame::new(self.frame_style, size, dpi);
                        let rounded = frame.clip(target, &self.factory)?;
                        if let Some(image) = &self.image {
                            let mut pending = if !self.group_preview.is_empty() {
                                super::annotations::Preview {
                                    draft: true,
                                    group: &self.group_preview,
                                    ..Default::default()
                                }
                            } else {
                                super::annotations::Preview {
                                    draft: true,
                                    offset: preview,
                                    replacement: self
                                        .path_drag
                                        .as_ref()
                                        .map(|drag| (drag.index, &drag.preview))
                                        .or_else(|| {
                                            selected.zip(self.selection_effect_preview.as_ref())
                                        }),
                                    hidden: self.inline_text_hidden,
                                    ..Default::default()
                                }
                            };
                            if scene.is_some() {
                                pending = Default::default();
                            }
                            pending.translation_effects = translation_effects;
                            raster::Local {
                                target,
                                brush: &resources.brush,
                                editor: painted,
                                viewport: self.viewport,
                                translation: translation.as_ref(),
                            }
                            .draw(
                                image,
                                self.erase_gesture.as_ref().or(self.erase_display.as_ref()),
                                &frame,
                                &mut resources.raster,
                                &mut resources.effects,
                                pending,
                                pass,
                            )?;
                            if pass.lower() {
                                return Ok(());
                            }
                            if let Some(scene) = scene {
                                scene.outline(target, &resources.brush, self.viewport);
                            }
                            if let Some(mask) = &self.palette_spotlight {
                                mask.present(target, self.viewport);
                            }
                            if let Some(views) = &self.extension_views {
                                views.draw(
                                    &self.editor,
                                    None,
                                    target,
                                    &resources.brush,
                                    (size, dpi),
                                )?;
                            }
                            drop(rounded);
                            if translation_hud {
                                super::translation_hud::draw(
                                    self.viewport,
                                    self.translation.as_ref().unwrap(),
                                    translation_interactive,
                                    target,
                                    &resources.brush,
                                )?;
                            }
                            if let Some(index) = selected {
                                let mut viewport = self.viewport;
                                if let Some((_, offset)) = preview {
                                    viewport.origin.x += offset.x * viewport.scale;
                                    viewport.origin.y += offset.y * viewport.scale;
                                }
                                let stroke = self
                                    .path_drag
                                    .as_ref()
                                    .map(|drag| &drag.preview)
                                    .or(self.selection_effect_preview.as_ref())
                                    .or_else(|| {
                                        self.group_preview
                                            .iter()
                                            .find(|(target, _)| *target == index)
                                            .map(|(_, stroke)| stroke)
                                    })
                                    .unwrap_or(&self.editor.elements()[index]);
                                super::selection::draw_outline(
                                    target,
                                    &resources.brush,
                                    stroke,
                                    viewport,
                                );
                                if self.rotation_drag.is_none()
                                    && self.scale_drag.is_none()
                                    && self.opacity_drag.is_none()
                                {
                                    super::path_handles::draw(
                                        target,
                                        &resources.brush,
                                        stroke,
                                        viewport,
                                    );
                                }
                            }
                        }
                        if let Some(indices) = group {
                            for &index in indices {
                                super::selection::draw_outline(
                                    target,
                                    &resources.brush,
                                    self.group_preview
                                        .binary_search_by_key(&index, |(index, _)| *index)
                                        .ok()
                                        .map(|position| &self.group_preview[position].1)
                                        .unwrap_or(&self.editor.elements()[index]),
                                    self.viewport,
                                );
                            }
                        }
                        super::multi_select_guides::draw(
                            target,
                            &resources.brush,
                            super::multi_select_guides::GuideState {
                                editor: &self.editor,
                                viewport: self.viewport,
                                group,
                                group_preview: &self.group_preview,
                                selection_drag: self.selection_drag,
                                selected,
                            },
                        );
                        overlays::paint_interaction_overlays(
                            overlays::OverlayRefs {
                                editor: &self.editor,
                                image: self.image.as_ref(),
                                viewport: self.viewport,
                                show_lock_marks: self.show_lock_marks,
                                source_link_color: self.source_link_color,
                                marquee: self.marquee.as_ref(),
                                crop_mode: self.crop_mode,
                                crop_drag: self.crop_drag.as_ref(),
                                crop_strip_mode: self.crop_strip.mode,
                                erase_gesture: self.erase_gesture.as_ref(),
                                live_pin: self.live_pin,
                                inline_callout: self.inline_callout.as_ref(),
                                callout_drag: self.callout_drag.as_ref(),
                                text_box_drag: self.text_box_drag.as_ref(),
                                ruler: &self.ruler,
                                pixel_hover: &self.pixel_hover,
                            },
                            target,
                            &resources.brush,
                            &mut resources.effects.annotations,
                            handles,
                            size,
                            dpi,
                            pass.lower(),
                            animation,
                        )
                    },
                )
            })?;
            if confirmed {
                self.confirmed_paints = self.confirmed_paints.saturating_add(1);
            }
            self.paints = self.paints.saturating_add(1);
            Ok(())
        }
    }
}
