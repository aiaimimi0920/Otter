//! Crop selection and StripCut/StripInsert gestures; commit once on release, live preview without full-res copies.
use super::{canvas::Canvas, edit_properties::crop::Mode};
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
use crate::editor::Tool;
#[cfg(test)]
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    crop_geometry::Rect,
    editor_strip::StripOp,
    raster_strip::{clamp_cut_range, clamp_insert_range, Axis},
    viewport::Point,
};
#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-canvas",
        feature = "test-capture"
    )
))]
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
#[cfg(test)]
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, VK_ESCAPE};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_MENU, VK_SHIFT};

#[path = "crop_dimensions.rs"]
pub(super) mod dimensions;
#[path = "crop_expand_paint.rs"]
mod expand_paint;
#[path = "crop_expand_ghost.rs"]
pub(super) mod ghost;
#[path = "crop_ghost_raster.rs"]
mod ghost_raster;
#[path = "crop_input_host.rs"]
mod host;
#[path = "crop_overlay_draw.rs"]
mod overlay_draw;
#[path = "crop_preview_window.rs"]
pub(super) mod preview;
#[path = "crop_preview_surface.rs"]
mod preview_surface;
#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-canvas",
        feature = "test-capture"
    )
))]
#[path = "crop_reframe_rotate_tests.rs"]
mod reframe_rotate_tests;
#[path = "crop_region_box.rs"]
mod region_box;
#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-canvas",
        feature = "test-capture"
    )
))]
#[path = "crop_strip_tests.rs"]
mod strip_tests;

pub(in crate::desktop) use host::{command, dispatch_drag, select_from_menu};
use overlay_draw::preview_spec;
pub(super) use overlay_draw::{draw, preview_source};
pub(super) use preview_surface::thumbnail;
pub(in crate::desktop) use preview_surface::Dib;

#[cfg(test)]
pub(in crate::desktop) unsafe fn append(
    menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    state: &super::State,
) -> windows::core::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let canvas = state.canvas.borrow();
    let display = state.resolved_display.borrow();
    let crop = display.as_ref().map_or_else(
        || canvas.editor.crop_view(),
        |frame| frame.editor.as_deref().and_then(|e| e.crop_view()),
    );
    AppendMenuW(
        menu,
        MF_STRING
            | if canvas.crop_mode {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
        START,
        &windows::core::HSTRING::from(crate::ui_text::text("action-crop-selection")),
    )?;
    AppendMenuW(
        menu,
        MF_STRING
            | if crop.is_some() {
                MF_ENABLED
            } else {
                MF_GRAYED
            },
        RESET,
        &windows::core::HSTRING::from(crate::ui_text::text("action-reset-crop")),
    )
}

fn thumbnail_layers(
    canvas: &Canvas,
) -> Option<(
    crate::raster_strip_sample::StripView,
    (u32, u32),
    crate::pixels::Pixels,
)> {
    let view = canvas.editor.strip_view()?;
    let image = canvas.image.as_ref()?;
    let scale = (720.0 / view.frame.width)
        .min(1120.0 / view.frame.height)
        .min(1.0);
    let (width, height) = (
        (view.frame.width * scale).round().max(1.0) as u32,
        (view.frame.height * scale).round().max(1.0) as u32,
    );
    let small = Rect {
        x: 0.0,
        y: 0.0,
        width: width as f64,
        height: height as f64,
    };
    let mapping = crate::image_projection::Projection {
        source: view.base.source,
        target: small,
    };
    let never = &crate::blur::NEVER_CANCEL;
    let base = crate::raster_projection::project_region_atomic(
        &image.pixels,
        (image.width, image.height),
        (width, height),
        mapping,
        never,
    )
    .ok()?;
    let layers = canvas.editor.layers()?;
    let pixels = if let Some(ann) = &layers.annotations {
        let ann = crate::raster_projection::project_atomic(
            ann,
            layers.annotation_dimensions(),
            (width, height),
            small,
            never,
        )
        .ok()?;
        crate::raster_source::compose_atomic(
            &crate::erase_layers::Layers {
                size: (width, height),
                base,
                annotations: Some(ann),
                annotation_size: None,
            },
            never,
        )
        .ok()?
    } else {
        base
    };
    Some((view, (width, height), pixels))
}

pub(in crate::desktop) const START: usize = 0x102E;
pub(in crate::desktop) const RESET: usize = 0x102F;
pub(in crate::desktop) const STRIP_CUT: usize = 0x1032;
pub(in crate::desktop) const STRIP_INSERT: usize = 0x1033;

pub(in crate::desktop) fn command_for_mode(mode: Mode) -> usize {
    match mode {
        Mode::Rect => START,
        Mode::StripCut => STRIP_CUT,
        Mode::StripInsert => STRIP_INSERT,
    }
}

pub(in crate::desktop) fn mode_for_command(command: usize) -> Option<Mode> {
    match command {
        START => Some(Mode::Rect),
        STRIP_CUT => Some(Mode::StripCut),
        STRIP_INSERT => Some(Mode::StripInsert),
        _ => None,
    }
}

pub(super) struct Drag {
    pub(super) start: Point,
    pub(super) end: Point,
    start_screen: Point,
    end_screen: Point,
    pub(super) region: Option<region_box::RegionGesture>,
    axis_tracker: crate::strip_axis_gesture::StripAxisTracker,
    pub(super) alt: bool,
    pub(super) shift: bool,
    pub(super) revision: u64,
    dpi_scale: f32,
    pub(super) sampled: std::cell::Cell<[Option<(u32, [u8; 4])>; 2]>,
    pub(super) edge_colors: std::cell::Cell<[Option<[u8; 4]>; 4]>,
    pub(super) thumbnail: std::cell::RefCell<Option<windows::core::Result<super::image::Image>>>,
}

impl Drag {
    pub(super) fn exceeds_threshold(&self) -> bool {
        match self.region {
            Some(region_box::RegionGesture::Handle(_)) => {
                self.end != self.start || self.alt || self.shift
            }
            Some(region_box::RegionGesture::Marquee) => {
                (self.end_screen.x - self.start_screen.x).abs() >= 4.0
                    || (self.end_screen.y - self.start_screen.y).abs() >= 4.0
            }
            None => self.axis_tracker.is_activated(),
        }
    }

    pub(super) fn axis(&self) -> Axis {
        self.axis_tracker.axis()
    }
}

pub(super) fn effective_mode(mode: Mode, alt: bool) -> Mode {
    match (mode, alt) {
        (Mode::StripCut, true) => Mode::StripInsert,
        (Mode::StripInsert, true) => Mode::StripCut,
        (other, _) => other,
    }
}

impl Canvas {
    pub(super) fn begin_crop(&mut self, screen: Point) -> bool {
        let alt = unsafe { GetKeyState(VK_MENU.0 as i32) < 0 };
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };
        let (point, region) = if self.crop_strip.mode == Mode::Rect {
            let Some(vis) = region_box::visible_rect(self) else {
                return false;
            };
            if let Some(handle) = region_box::hit_handle(vis, self.viewport, screen) {
                let Some(pt) = region_box::vis_point_unclamped(self, screen) else {
                    return false;
                };
                (pt, Some(region_box::RegionGesture::Handle(handle)))
            } else {
                let Some(doc_pt) = self.image_point(screen, false) else {
                    return false;
                };
                let pt = Point {
                    x: doc_pt.x - vis.x as f32,
                    y: doc_pt.y - vis.y as f32,
                };
                (pt, Some(region_box::RegionGesture::Marquee))
            }
        } else {
            let Some(pt) = self.image_point(screen, false) else {
                return false;
            };
            (pt, None)
        };
        self.crop_drag = Some(Drag {
            start: point,
            end: point,
            start_screen: screen,
            end_screen: screen,
            region,
            axis_tracker: crate::strip_axis_gesture::StripAxisTracker::new(
                screen,
                Some(self.last_pointer_time),
            ),
            alt,
            shift,
            revision: self.editor.revision(),
            dpi_scale: 1.0,
            sampled: Default::default(),
            edge_colors: Default::default(),
            thumbnail: Default::default(),
        });
        // Share gesture-admission markers so wheel input/asynchronous delivery cannot change coordinate systems during dragging.
        self.selection_drag = Some((point, Point::default()));
        true
    }

    pub(super) fn move_crop(&mut self, screen: Point) -> bool {
        let is_region = self.crop_drag.as_ref().is_some_and(|d| d.region.is_some());
        let Some(point) = (if is_region {
            region_box::vis_point_unclamped(self, screen)
        } else {
            self.image_point(screen, true)
        }) else {
            return false;
        };
        let time = self.last_pointer_time;
        let Some(drag) = self.crop_drag.as_mut() else {
            return false;
        };
        if drag.revision != self.editor.revision() {
            self.cancel_gesture();
            return true;
        }
        let prev_axis = drag.axis_tracker.axis();
        let prev_active = drag.axis_tracker.is_activated();
        if drag.region.is_none() {
            drag.axis_tracker.sample(screen, drag.dpi_scale, Some(time));
        }
        let changed = point != drag.end
            || screen != drag.end_screen
            || drag.axis_tracker.axis() != prev_axis
            || drag.axis_tracker.is_activated() != prev_active;
        drag.end = point;
        drag.end_screen = screen;
        changed
    }

    pub(super) fn set_crop_alt(&mut self, alt: bool) -> bool {
        let Some(drag) = self.crop_drag.as_mut() else {
            return false;
        };
        if drag.alt == alt {
            return false;
        }
        drag.alt = alt;
        true
    }

    pub(super) fn set_crop_shift(&mut self, shift: bool) -> bool {
        let Some(drag) = self.crop_drag.as_mut() else {
            return false;
        };
        if drag.shift == shift {
            return false;
        }
        drag.shift = shift;
        true
    }

    pub(super) fn finish_crop(&mut self) -> bool {
        let Some(drag) = self.crop_drag.take() else {
            return false;
        };
        self.selection_drag = None;
        if drag.revision != self.editor.revision() || !drag.exceeds_threshold() {
            return true;
        }
        if let Some(rg) = drag.region {
            let Some(vis) = region_box::visible_rect(self) else {
                return true;
            };
            let (vw, vh) = (vis.width as f32, vis.height as f32);
            let (l, t, r, b) =
                region_box::compute_box((vw, vh), rg, drag.start, drag.end, drag.alt, drag.shift);
            if r - l < 4.0 || b - t < 4.0 {
                return true;
            }
            if region_box::is_float_inward((l, t, r, b), (vw, vh)) {
                if l <= 1e-3 && t <= 1e-3 && (r - vw).abs() <= 1e-3 && (b - vh).abs() <= 1e-3 {
                    return true;
                }
                let offset = self
                    .editor
                    .crop_view()
                    .map_or((0.0, 0.0), |v| (v.source.rect.x, v.source.rect.y));
                super::crop_apply::prepare(
                    self,
                    Some(Rect {
                        x: vis.x + f64::from(l) - offset.0,
                        y: vis.y + f64::from(t) - offset.1,
                        width: f64::from(r - l),
                        height: f64::from(b - t),
                    }),
                );
                return true;
            }
            let int_rect = region_box::to_int_rect((l, t, r, b));
            let vis_sz = (vis.width.ceil() as u32, vis.height.ceil() as u32);
            if int_rect.is_full(vis_sz) {
                return true;
            }
            if int_rect.is_pure_inward(vis_sz) {
                let offset = self
                    .editor
                    .crop_view()
                    .map_or((0.0, 0.0), |v| (v.source.rect.x, v.source.rect.y));
                let Some((iw, ih)) = int_rect.dimensions() else {
                    return true;
                };
                super::crop_apply::prepare(
                    self,
                    Some(Rect {
                        x: vis.x + f64::from(int_rect.left) - offset.0,
                        y: vis.y + f64::from(int_rect.top) - offset.1,
                        width: f64::from(iw),
                        height: f64::from(ih),
                    }),
                );
            } else if int_rect.has_outward_expansion(vis_sz) {
                super::crop_apply::prepare_reframe(self, int_rect, self.crop_strip.strip_fill());
            }
            return true;
        }
        let mode = effective_mode(self.crop_strip.mode, drag.alt);
        let Some(vis) = self.editor.strip_view() else {
            return true;
        };
        let axis = drag.axis();
        let (a0, a1, len) = match axis {
            Axis::Horizontal => (
                drag.start.y - vis.frame.y as f32,
                drag.end.y - vis.frame.y as f32,
                vis.size.1,
            ),
            Axis::Vertical => (
                drag.start.x - vis.frame.x as f32,
                drag.end.x - vis.frame.x as f32,
                vis.size.0,
            ),
        };
        let op = match mode {
            Mode::StripCut => {
                let Some((start, end)) = clamp_cut_range(
                    len,
                    a0.round().clamp(0.0, len as f32) as u32,
                    a1.round().clamp(0.0, len as f32) as u32,
                ) else {
                    return true;
                };
                StripOp::Cut {
                    axis,
                    start,
                    end,
                    seam_hint: self.crop_strip.seam_hint,
                }
            }
            Mode::StripInsert => {
                let Some((split, delta)) = clamp_insert_range(
                    len,
                    a0.round().clamp(0.0, len as f32) as u32,
                    (a1 - a0).abs().round() as u32,
                ) else {
                    return true;
                };
                StripOp::Insert {
                    axis,
                    split,
                    delta,
                    fill: self.crop_strip.strip_fill(),
                }
            }
            Mode::Rect => unreachable!(),
        };
        super::crop_apply::prepare_strip(self, op);
        true
    }
}
