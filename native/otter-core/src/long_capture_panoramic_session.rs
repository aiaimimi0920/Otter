//! Unified 1D/2D panoramic long-capture session with smart sticky/FAB removal,
//! 2-level pyramid registration, local anchor loop-closure, and 3-state finish cropping.
use super::{
    panoramic::{exact_step, local_anchor_resnap, register, PanoramicMatch, Search},
    panoramic_compose::{compose_panoramic, render_minimap, PanoramicMinimap},
    sticky::{analyze_temporal_stability, chrome, StickyBands, StickyConfig, StickyMask},
    Axis, Error, Frame, OutputTarget, SpatialAppend, SpatialComposite, SpatialFrame, MAX_FRAMES,
    MAX_INPUT_PIXELS,
};
use crate::wave3_prefs::{LongCaptureMode, LongCapturePrefs, PanoramicCropMode};
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "long_capture_panoramic_retention.rs"]
mod retention;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanoramicStatus {
    pub mode: LongCaptureMode,
    pub sticky_enabled: bool,
    pub crop_mode: PanoramicCropMode,
    pub sticky_detected: bool,
    pub loop_closed: bool,
    pub coverage_pct: u8,
    pub envelope_size: (u32, u32),
}

pub struct PanoramicSession {
    mode: LongCaptureMode,
    sticky_enabled: bool,
    crop_mode: PanoramicCropMode,
    frames: Vec<SpatialFrame>,
    motions: Vec<(i64, i64)>,
    view_start: usize,
    previous_exact: bool,
    sticky_mask: StickyMask,
    cursor: (i64, i64),
    velocity: (i64, i64),
    detected_1d_axis: Option<Axis>,
    pub(super) direction: Option<super::Direction>,
    loop_closed_last: bool,
    last_coverage_pct: u8,
    envelope_size: (u32, u32),
    input_total: u64,
    accepted: usize,
    view_samples: usize,
    output: OutputTarget,
}

impl PanoramicSession {
    pub fn new(first: Frame, prefs: LongCapturePrefs, output: OutputTarget) -> Result<Self, Error> {
        let (w, h) = first.dimensions();
        output.check(w, h)?;
        let total = u64::from(w) * u64::from(h);
        Ok(Self {
            mode: prefs.last_mode,
            sticky_enabled: prefs.sticky_filter,
            crop_mode: prefs.crop_mode,
            frames: vec![SpatialFrame {
                frame: first,
                x: 0,
                y: 0,
            }],
            motions: Vec::new(),
            view_start: 0,
            previous_exact: false,
            sticky_mask: StickyMask::empty(),
            cursor: (0, 0),
            velocity: (0, 0),
            detected_1d_axis: None,
            direction: None,
            loop_closed_last: false,
            last_coverage_pct: 100,
            envelope_size: (w, h),
            input_total: total,
            accepted: 1,
            view_samples: 1,
            output,
        })
    }

    pub fn mode(&self) -> LongCaptureMode {
        self.mode
    }
    pub fn set_mode(&mut self, mode: LongCaptureMode) {
        self.mode = mode;
        if mode == LongCaptureMode::Panoramic2D {
            self.detected_1d_axis = None;
            self.direction = None;
        }
    }
    pub fn sticky_enabled(&self) -> bool {
        self.sticky_enabled
    }
    pub fn set_sticky_enabled(&mut self, enabled: bool) {
        self.sticky_enabled = enabled;
    }
    pub fn crop_mode(&self) -> PanoramicCropMode {
        self.crop_mode
    }
    pub fn set_crop_mode(&mut self, crop_mode: PanoramicCropMode) {
        self.crop_mode = crop_mode;
    }
    pub fn frame_count(&self) -> usize {
        self.accepted
    }
    pub fn position(&self) -> (i64, i64) {
        self.cursor
    }
    pub fn detected_axis(&self) -> Option<Axis> {
        self.detected_1d_axis
    }
    pub fn sticky_mask(&self) -> &StickyMask {
        if self.sticky_enabled {
            &self.sticky_mask
        } else {
            &EMPTY_MASK
        }
    }
    pub fn loop_closed_last(&self) -> bool {
        self.loop_closed_last
    }
    pub fn status(&self) -> PanoramicStatus {
        PanoramicStatus {
            mode: self.mode,
            sticky_enabled: self.sticky_enabled,
            crop_mode: self.crop_mode,
            sticky_detected: self.sticky_mask().has_any(),
            loop_closed: self.loop_closed_last,
            coverage_pct: self.last_coverage_pct,
            envelope_size: self.envelope_size,
        }
    }

    pub fn admit_next(&self) -> Result<(), Error> {
        self.check_limits()?;
        // The live source needs up to three simultaneous stabilization buffers.
        let (w, h) = self.frames[0].frame.dimensions();
        if crate::pixels::available() < w as usize * h as usize * 12 {
            return Err(Error::InputLimit);
        }
        Ok(())
    }

    fn check_limits(&self) -> Result<(), Error> {
        if self.accepted >= MAX_FRAMES {
            return Err(Error::FrameLimit);
        }
        let (w, h) = self.frames[0].frame.dimensions();
        if self.input_total + u64::from(w) * u64::from(h) > MAX_INPUT_PIXELS {
            return Err(Error::InputLimit);
        }
        Ok(())
    }

    pub fn append(&mut self, frame: Frame, cancel: &AtomicBool) -> Result<SpatialAppend, Error> {
        self.append_at(frame, (0, 0), cancel)
    }
    pub(super) fn append_at(
        &mut self,
        frame: Frame,
        movement: (i64, i64),
        cancel: &AtomicBool,
    ) -> Result<SpatialAppend, Error> {
        self.append_on_axis(frame, movement, None, cancel)
    }
    // An explicit navigation step may turn in Auto. Update the passive lock
    // only if the new axis is verified and the frame actually commits.
    pub(super) fn append_on_axis(
        &mut self,
        frame: Frame,
        movement: (i64, i64),
        requested: Option<Axis>,
        cancel: &AtomicBool,
    ) -> Result<SpatialAppend, Error> {
        self.append_with_headroom(frame, movement, requested, cancel, crate::pixels::available)
    }

    fn append_with_headroom(
        &mut self,
        frame: Frame,
        movement: (i64, i64),
        requested: Option<Axis>,
        cancel: &AtomicBool,
        available: impl FnOnce() -> usize,
    ) -> Result<SpatialAppend, Error> {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let prev = &self.frames.last().expect("non-empty").frame;
        if prev.dimensions() != frame.dimensions() {
            return Err(Error::Dimensions);
        }
        if movement == (0, 0) && frame.bytes() == prev.bytes() {
            return Ok(SpatialAppend::Duplicate);
        }
        if movement.0.unsigned_abs() >= u64::from(frame.width)
            || movement.1.unsigned_abs() >= u64::from(frame.height)
        {
            return Err(Error::CrossAxis);
        }
        self.check_limits()?;
        let mask_opt =
            (self.sticky_enabled && self.sticky_mask.has_any()).then_some(&self.sticky_mask);
        // A drag/arrow is axial even on a 2D canvas. A late horizontal
        // repaint after a vertical turn must not advance the active branch.
        let axis_lock = requested.or(self.detected_1d_axis);
        let matched = register(
            prev,
            &frame,
            None,
            Search {
                velocity: match requested {
                    Some(Axis::Vertical) => (0, self.velocity.1),
                    Some(Axis::Horizontal) => (self.velocity.0, 0),
                    None => self.velocity,
                },
                axis: axis_lock,
                movement,
                auto: self.mode == LongCaptureMode::Auto1D || requested.is_some(),
            },
            mask_opt,
            cancel,
        )?;
        let (dx, dy) = match matched {
            // Never commit a new physical reference while leaving the mosaic behind.
            PanoramicMatch::Duplicate if movement != (0, 0) => {
                return Ok(SpatialAppend::Rejected(super::ApproximateMatch::NoOverlap))
            }
            PanoramicMatch::Duplicate => return Ok(SpatialAppend::Duplicate),
            PanoramicMatch::Rejected(reason) => return Ok(SpatialAppend::Rejected(reason)),
            PanoramicMatch::Offset { dx, dy, .. } => (dx, dy),
        };
        // A physical nudge is not page motion. Never project a diagonal match.
        let mut next_axis = self.detected_1d_axis;
        let mut direction = self.direction;
        if self.mode == LongCaptureMode::Auto1D && (dx, dy) != movement {
            let (axis, delta) = if dx == movement.0 {
                (Axis::Vertical, dy - movement.1)
            } else {
                (Axis::Horizontal, dx - movement.0)
            };
            next_axis = Some(axis);
            direction = super::Direction::from_offset(axis, delta);
        }
        let pred_x = self.cursor.0.checked_add(dx).ok_or(Error::OutputLimit)?;
        let pred_y = self.cursor.1.checked_add(dy).ok_or(Error::OutputLimit)?;

        // Loop-closure anchor re-snap when roaming over previously captured territory.
        let mut final_xy = (pred_x, pred_y);
        let mut loop_closed = false;
        if movement == (0, 0) && self.mode == LongCaptureMode::Panoramic2D && self.frames.len() >= 3
        {
            if let Some(snapped) =
                local_anchor_resnap(&self.frames, &frame, (pred_x, pred_y), mask_opt, cancel)?
            {
                let consistent = match requested {
                    Some(Axis::Vertical) => {
                        snapped.0 == pred_x && (snapped.1 - self.cursor.1).signum() == dy.signum()
                    }
                    Some(Axis::Horizontal) => {
                        snapped.1 == pred_y && (snapped.0 - self.cursor.0).signum() == dx.signum()
                    }
                    None => true,
                };
                if consistent {
                    final_xy = snapped;
                    loop_closed = true;
                }
            }
        }
        let total =
            self.input_total + u64::from(frame.dimensions().0) * u64::from(frame.dimensions().1);
        self.frames.try_reserve(1).map_err(|_| Error::Budget)?;
        self.frames.push(SpatialFrame {
            frame,
            x: final_xy.0,
            y: final_xy.1,
        });
        let motion = (final_xy.0 - self.cursor.0, final_xy.1 - self.cursor.1);
        self.motions.push(motion);
        let admitted = super::spatial::bounds(&self.frames, cancel).and_then(|bounds| {
            self.check_finish_space(bounds, available(), cancel)?;
            let last = self.frames.len() - 1;
            // A physical step changes screen coordinates relative to the crop.
            // Only compare samples from the same physical viewport.
            let steps = if movement == (0, 0) {
                last - self.view_start
            } else {
                0
            };
            // If the complete world overlap is identical, there cannot be a
            // single screen-fixed pixel contradicting that displacement.
            let a = &self.frames[last - 1].frame;
            let b = &self.frames[last].frame;
            let exact = steps > 0 && exact_step(a, b, motion, cancel)?;
            let mut edges = if steps == 0 {
                StickyBands::default()
            } else {
                self.sticky_mask.chrome
            };
            if steps > 0 && !exact && motion.0 == 0 {
                edges.combine_chrome(chrome::detect(a, b, motion.1, cancel)?);
            }
            let previous_side = self.sticky_mask.sidebars.get(last - 1).copied().flatten();
            let mut sidebar = if steps > 0 && !exact {
                super::sticky::sidebar::detect(
                    &self.frames,
                    steps,
                    previous_side,
                    edges.top,
                    cancel,
                )?
            } else {
                None
            };
            let released = match previous_side {
                Some(side) if steps > 0 && sidebar.is_none() => {
                    side.on_release(&self.frames, cancel)?
                }
                None if steps > 0 && !exact && sidebar.is_none() => {
                    let crossing = super::sticky::sidebar::crossing(&self.frames, edges, cancel)?;
                    if motion.1 > 0 {
                        sidebar = crossing;
                        None
                    } else {
                        crossing
                    }
                }
                _ => None,
            };
            let aligned = match sidebar {
                Some(s) => s.column.body_aligned(a, b, motion.1, cancel)?,
                None => exact,
            };
            let prior = self.sticky_mask.rails.get(last - 1).copied().flatten();
            let rail = if steps == 0 || aligned {
                None
            } else {
                super::sticky::rail::detect(
                    &self.frames[last - 1].frame,
                    &self.frames[last].frame,
                    motion,
                    prior,
                    cancel,
                )?
            };
            let island = if steps > 0 && !aligned && (steps == 1 || !self.previous_exact) {
                super::sticky::floating::detect(&self.frames, steps.min(2), cancel)?
            } else {
                None
            };
            if movement != (0, 0) {
                self.sticky_mask
                    .replace_geometry(StickyMask::empty(), Some(last));
            } else if (self.view_samples + 1).is_multiple_of(3) {
                let mask = if aligned && self.previous_exact {
                    StickyMask::empty()
                } else {
                    let start = self.frames.len() - 3;
                    let frames: Vec<_> = self.frames[start..].iter().map(|s| &s.frame).collect();
                    analyze_temporal_stability(
                        &frames,
                        &self.motions[start..],
                        StickyConfig::default(),
                        cancel,
                    )?
                };
                self.sticky_mask.replace_geometry(mask, None);
            }
            self.sticky_mask.chrome = edges;
            self.sticky_mask.bands.include_chrome(edges);
            self.previous_exact = aligned;
            if let Some(released) = released {
                let map = &mut self.sticky_mask.sidebars;
                map.resize(last, None);
                map[previous_side.unwrap_or(released).source..last].fill(Some(released));
            }
            if let Some(side) = sidebar {
                let map = &mut self.sticky_mask.sidebars;
                map.resize(last + 1, None);
                if previous_side.is_none() {
                    map[side.source..last].fill(Some(side));
                }
                map[last] = Some(side);
            }
            if let Some(island) = island {
                let maps = &mut self.sticky_mask.floating;
                maps.resize(last + 1, None);
                for slot in &mut maps[last - steps.min(2)..=last] {
                    if slot.as_ref().is_none_or(|m| m.provisional()) {
                        *slot = Some(island.clone());
                    }
                }
            }
            // Pair evidence also covers the very first frame. Keep the mask
            // local to that pair: a later 2D turn must not blank earlier ink.
            if rail.is_some() || !self.sticky_mask.rails.is_empty() {
                self.sticky_mask.rails.resize(last + 1, None);
                if prior.is_none() {
                    self.sticky_mask.rails[last - 1] = rail;
                }
                self.sticky_mask.rails[last] = rail;
            }
            Ok(bounds)
        });
        let bounds = match admitted {
            Ok(b) => b,
            Err(e) => {
                self.frames.pop();
                self.motions.pop();
                return Err(e);
            }
        };
        if movement != (0, 0) {
            self.view_start = self.frames.len() - 1;
            self.view_samples = 1;
        } else {
            self.view_samples += 1;
        }
        self.velocity = (motion.0 - movement.0, motion.1 - movement.1);
        self.direction = direction;
        self.cursor = final_xy;
        self.detected_1d_axis = next_axis;
        self.loop_closed_last = loop_closed;
        self.envelope_size = (bounds.2, bounds.3);
        self.input_total = total;
        self.accepted += 1;
        self.compact_scroll();

        Ok(SpatialAppend::Added {
            x: final_xy.0,
            y: final_xy.1,
        })
    }

    pub fn compose(&self, cancel: &AtomicBool) -> Result<SpatialComposite, Error> {
        let mask = if self.sticky_enabled {
            &self.sticky_mask
        } else {
            &EMPTY_MASK
        };
        let out = compose_panoramic(&self.frames, mask, self.crop_mode, cancel)?;
        self.output.check(out.width, out.height)?;
        Ok(out)
    }

    pub fn preview_minimap(&mut self, cancel: &AtomicBool) -> Result<PanoramicMinimap, Error> {
        let (w, h) = self.frames[0].frame.dimensions();
        let active_vp = (self.cursor.0, self.cursor.1, w, h);
        let mut mm = render_minimap(
            &self.frames,
            if self.sticky_enabled {
                &self.sticky_mask
            } else {
                &EMPTY_MASK
            },
            active_vp,
            self.loop_closed_last,
            cancel,
        )?;
        mm.frame_count = self.accepted;
        self.last_coverage_pct = mm.coverage_pct;
        self.envelope_size = mm.envelope_size;
        Ok(mm)
    }
}

static EMPTY_MASK: StickyMask = StickyMask::empty();

#[cfg(test)]
#[path = "long_capture_panoramic_tests.rs"]
mod tests;
