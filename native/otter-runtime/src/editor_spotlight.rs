//! Document-wide spotlight dimming and background depth-of-field blur state.
//! Individual spotlight strokes carry geometry only; blur textures are shared zero-copy in history.
use super::{EditError, Editor, Tool};
use crate::blur_image::BlurImage;

#[derive(Clone, Debug)]
pub struct SpotlightState {
    pub percent: u8,
    pub blur_px: u8,
    pub blur_image: Option<BlurImage>,
}

impl Default for SpotlightState {
    fn default() -> Self {
        Self {
            percent: 60,
            blur_px: 0,
            blur_image: None,
        }
    }
}

impl PartialEq for SpotlightState {
    fn eq(&self, other: &Self) -> bool {
        self.percent == other.percent
            && self.blur_px == other.blur_px
            && same_blur_image(&self.blur_image, &other.blur_image)
    }
}

impl Eq for SpotlightState {}

fn same_blur_image(a: &Option<BlurImage>, b: &Option<BlurImage>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.width() == y.width()
                && x.height() == y.height()
                && x.strength().to_bits() == y.strength().to_bits()
                && x.pixels().same_storage(y.pixels())
        }
        _ => false,
    }
}

impl Tool {
    pub fn spotlight(self) -> bool {
        matches!(self, Self::SpotRect | Self::SpotRounded | Self::SpotEllipse)
    }
}

impl Editor {
    pub fn has_spotlight(&self) -> bool {
        self.elements
            .iter()
            .chain(self.draft.iter())
            .any(|s| s.tool.spotlight())
    }
    pub fn spotlight_percent(&self) -> u8 {
        self.spotlight.percent
    }
    /// Applies persisted creation-default spotlight density only when no spotlight exists yet.
    pub fn sync_default_spotlight_percent(&mut self, value: u8) {
        if value <= 90 && !self.has_spotlight() && self.draft.is_none() {
            self.spotlight.percent = value;
        }
    }
    pub fn spotlight_blur_px(&self) -> u8 {
        self.spotlight.blur_px
    }
    pub fn spotlight_blur_image(&self) -> Option<&BlurImage> {
        self.spotlight.blur_image.as_ref()
    }
    pub fn set_spotlight_percent(&mut self, value: u8) -> Result<(), EditError> {
        if value > 90 {
            return Err(EditError::InvalidPoint);
        }
        if self.spotlight.percent != value {
            if self.draft.is_some() {
                return Err(EditError::InvalidPoint);
            }
            let previous = self.spotlight.clone();
            self.retained_points -= self
                .history
                .record(crate::edit_history::Entry::spotlight(previous));
            self.spotlight.percent = value;
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(())
    }
    pub fn set_spotlight_blur(
        &mut self,
        blur_px: u8,
        image: Option<BlurImage>,
    ) -> Result<bool, EditError> {
        if self.draft.is_some() || blur_px > 48 {
            return Err(EditError::InvalidPoint);
        }
        match (blur_px, &image) {
            (0, None) => {}
            (1..=48, Some(img)) => {
                let valid = img.strength() == f32::from(blur_px)
                    && self
                        .raster
                        .as_ref()
                        .is_some_and(|l| (img.width(), img.height()) == l.size);
                if !valid {
                    return Err(EditError::InvalidPoint);
                }
            }
            _ => return Err(EditError::InvalidPoint),
        }
        if self.spotlight.blur_px == blur_px && same_blur_image(&self.spotlight.blur_image, &image)
        {
            return Ok(false);
        }
        let previous = self.spotlight.clone();
        self.retained_points -= self
            .history
            .record(crate::edit_history::Entry::spotlight(previous));
        self.spotlight.blur_px = blur_px;
        self.spotlight.blur_image = image;
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }
    /// Attach a lazily computed blur snapshot for a restored session without recording undo history.
    pub fn hydrate_spotlight_blur(&mut self, image: BlurImage) -> Result<bool, EditError> {
        if self.spotlight.blur_px == 0 || self.spotlight.blur_image.is_some() {
            return Ok(false);
        }
        let valid = image.strength() == f32::from(self.spotlight.blur_px)
            && self
                .raster
                .as_ref()
                .is_some_and(|l| (image.width(), image.height()) == l.size);
        if !valid {
            return Err(EditError::InvalidPoint);
        }
        self.spotlight.blur_image = Some(image);
        Ok(true)
    }
    /// Attach an export-density blur snapshot on a detached export copy without touching active history.
    pub fn with_detached_spotlight_blur(mut self, image: BlurImage) -> Result<Self, EditError> {
        if !self.history.is_empty()
            || self.draft.is_some()
            || self.spotlight.blur_px == 0
            || image.strength() != f32::from(self.spotlight.blur_px)
        {
            return Err(EditError::InvalidPoint);
        }
        self.spotlight.blur_image = Some(image);
        Ok(self)
    }
    pub(crate) fn restore_spotlight_percent(&mut self, value: u8) -> Result<(), EditError> {
        if self.revision != 0 || value > 90 {
            return Err(EditError::InvalidPoint);
        }
        self.spotlight.percent = value;
        Ok(())
    }
    pub(crate) fn restore_spotlight_blur_px(&mut self, value: u8) -> Result<(), EditError> {
        if self.revision != 0 || value > 48 {
            return Err(EditError::InvalidPoint);
        }
        self.spotlight.blur_px = value;
        self.spotlight.blur_image = None;
        Ok(())
    }
    pub fn set_spotlight_shape(&mut self, index: usize, tool: Tool) -> Result<bool, EditError> {
        if !tool.spotlight() {
            return Err(EditError::InvalidPoint);
        }
        let Some(s) = self.elements.get(index) else {
            return Ok(false);
        };
        if !s.tool.spotlight() || s.tool == tool {
            return Ok(false);
        }
        let mut next = s.clone();
        next.tool = tool;
        if tool == Tool::SpotRounded && next.corner_radius == 0.0 {
            next.corner_radius = 12.0;
        }
        self.commit_label_preview(index, next)
    }
}

#[cfg(test)]
#[path = "editor_spotlight_tests.rs"]
mod tests;
