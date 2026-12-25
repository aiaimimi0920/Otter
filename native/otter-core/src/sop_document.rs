//! Pure SOP Tutorial Capture document model, step-list operations, focus-crop geometry,
//! and PBGRA highlight/serial-badge overlay rendering (`#D9FF38` accent).
use crate::wave3_prefs::StepCropMode;

#[path = "sop_overlay.rs"]
mod overlay;
pub(crate) use overlay::draw_bitmap_digits;
pub use overlay::{badge_bounds, render_step_overlay};

pub const MAX_SOP_STEPS: usize = 64;
const DEFAULT_FOCUS_W: u32 = 560;
const DEFAULT_FOCUS_H: u32 = 340;
const FOCUS_PAD: u32 = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SopRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl SopRect {
    pub fn right(self) -> u32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> u32 {
        self.y.saturating_add(self.height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SopStep {
    pub id: u64,
    pub title: String,
    pub note: String,
    pub frame_ref: String,
    pub frame_size: (u32, u32),
    pub click_pt: (u32, u32),
    pub control_box: Option<SopRect>,
    /// Dropped images have no recorded click until the user places one.
    pub marked: bool,
    pub crop_mode: StepCropMode,
    /// Full source coordinates; cropping never discards hidden masks.
    pub masks: Vec<SopRect>,
    /// Retained only until the generated caption is edited or its mask is removed.
    pub original_title: Option<String>,
    pub serial: Option<u8>,
}

#[path = "sop_hit_box.rs"]
mod hit_box;
pub use hit_box::{resolve_control, visual_control};

pub const MAX_MASKS: usize = 256;
impl SopStep {
    pub fn has_masks(&self) -> bool {
        !self.masks.is_empty() || self.original_title.is_some()
    }

    pub fn clear_masks(&mut self) {
        self.masks.clear();
        if let Some(title) = self.original_title.take() {
            self.title = title;
        }
    }
    pub fn number(&self, index: usize) -> usize {
        self.serial
            .filter(|n| (1..=99).contains(n))
            .map(usize::from)
            .unwrap_or(index + 1)
    }

    pub fn add_mask(&mut self, r: SopRect) -> bool {
        if r.width == 0
            || r.height == 0
            || r.right() > self.frame_size.0
            || r.bottom() > self.frame_size.1
            || self.masks.len() >= MAX_MASKS
            || self.masks.contains(&r)
        {
            return false;
        }
        self.masks.push(r);
        true
    }
}

#[derive(Clone, Debug)]
pub struct SopDocument {
    pub title: String,
    pub steps: Vec<SopStep>,
    next_id: u64,
}

impl SopDocument {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            steps: Vec::new(),
            next_id: 1,
        }
    }

    /// Push a new step while enforcing `MAX_SOP_STEPS = 64`. Returns the assigned step ID.
    pub fn push(
        &mut self,
        title: impl Into<String>,
        note: impl Into<String>,
        frame_ref: impl Into<String>,
        frame_size: (u32, u32),
        click_pt: (u32, u32),
        control_box: Option<SopRect>,
        crop_mode: StepCropMode,
    ) -> Option<u64> {
        if self.steps.len() >= MAX_SOP_STEPS {
            return None;
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.steps.push(SopStep {
            id,
            title: title.into(),
            note: note.into(),
            frame_ref: frame_ref.into(),
            frame_size,
            click_pt,
            control_box: focus_control(frame_size, click_pt, control_box),
            marked: true,
            crop_mode,
            masks: Vec::new(),
            original_title: None,
            serial: None,
        });
        Some(id)
    }

    /// Reorder step from `from` to `to`, keeping sequential `1..=N` numbering implicitly by index.
    pub fn move_step(&mut self, from: usize, to: usize) -> bool {
        if from >= self.steps.len() || to >= self.steps.len() || from == to {
            return false;
        }
        let step = self.steps.remove(from);
        self.steps.insert(to, step);
        true
    }

    pub fn delete(&mut self, index: usize) -> Option<SopStep> {
        if index >= self.steps.len() {
            return None;
        }
        Some(self.steps.remove(index))
    }

    pub fn is_full(&self) -> bool {
        self.steps.len() >= MAX_SOP_STEPS
    }
}

/// UIA can return a document pane, or a stale rectangle from before a window moved.
/// Decide in frame coordinates, before translation into a crop can hide a bad hit.
pub fn focus_control(
    frame_size: (u32, u32),
    click_pt: (u32, u32),
    control_box: Option<SopRect>,
) -> Option<SopRect> {
    let r = control_box?;
    let (w, h) = frame_size;
    let right = r.x.checked_add(r.width)?;
    let bottom = r.y.checked_add(r.height)?;
    let contains_click = (r.x..right).contains(&click_pt.0) && (r.y..bottom).contains(&click_pt.1);
    // Retain long, shallow controls but not large panes. The relative check also
    // covers a small dialog whose entire root fits inside the default crop.
    (contains_click
        && right <= w
        && bottom <= h
        && r.width <= DEFAULT_FOCUS_W
        && r.height <= DEFAULT_FOCUS_H
        && r.width * r.height <= DEFAULT_FOCUS_W * DEFAULT_FOCUS_H / 4
        && (r.width * 5 / 4 < w || r.height * 5 / 4 < h))
        .then_some(r)
}

/// Compute a clamped focus crop viewport centered around `control_box` (or `click_pt`).
pub fn compute_focus_crop(
    frame_size: (u32, u32),
    click_pt: (u32, u32),
    control_box: Option<SopRect>,
) -> SopRect {
    let (fw, fh) = frame_size;
    if fw == 0 || fh == 0 {
        return SopRect {
            x: 0,
            y: 0,
            width: fw,
            height: fh,
        };
    }
    let (cx, cy, target_w, target_h) = match focus_control(frame_size, click_pt, control_box) {
        Some(r) => (
            r.x.saturating_add(r.width / 2),
            r.y.saturating_add(r.height / 2),
            r.width.saturating_add(FOCUS_PAD * 2).max(DEFAULT_FOCUS_W),
            r.height.saturating_add(FOCUS_PAD * 2).max(DEFAULT_FOCUS_H),
        ),
        _ => (
            click_pt.0.min(fw.saturating_sub(1)),
            click_pt.1.min(fh.saturating_sub(1)),
            DEFAULT_FOCUS_W,
            DEFAULT_FOCUS_H,
        ),
    };
    let crop_w = target_w.min(fw);
    let crop_h = target_h.min(fh);
    let x = cx.saturating_sub(crop_w / 2).min(fw - crop_w);
    let y = cy.saturating_sub(crop_h / 2).min(fh - crop_h);
    SopRect {
        x,
        y,
        width: crop_w,
        height: crop_h,
    }
}

#[cfg(test)]
#[path = "sop_document_tests.rs"]
mod tests;
