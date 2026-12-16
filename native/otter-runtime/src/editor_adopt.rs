//! One transaction adopts display provenance as an editable document; preserve original documents/history and share pixels without copying.
use super::*;
use crate::edit_history::Document;

#[cfg(test)]
#[path = "editor_adopt_tests.rs"]
mod tests;

impl Editor {
    pub fn adopt_snapshot(
        &mut self,
        expected_revision: u64,
        source: &Editor,
    ) -> Result<bool, EditError> {
        if self.revision != expected_revision || self.draft.is_some() || source.draft.is_some() {
            return Ok(false);
        }
        let points = source
            .elements
            .iter()
            .map(|stroke| stroke.points.len())
            .sum::<usize>();
        if source.elements.len() > MAX_ELEMENTS
            || self
                .retained_points
                .checked_add(points)
                .is_none_or(|total| total > MAX_TOTAL_POINTS)
        {
            return Err(EditError::BudgetExceeded);
        }
        // Clone bounded vectors first; subsequent ownership swaps have no recoverable failures and adopt neither source history nor drafts.
        let elements = source.elements.clone();
        let previous = Document {
            elements: std::mem::replace(&mut self.elements, elements),
            serial: std::mem::replace(&mut self.serial_count, source.serial_count),
            raster: std::mem::replace(&mut self.raster, source.raster.clone()),
            crop: std::mem::replace(&mut self.crop, source.crop),
            logical_size: std::mem::replace(&mut self.logical_size, source.logical_size),
            mirror: std::mem::replace(&mut self.mirror, source.mirror),
            spotlight: std::mem::replace(&mut self.spotlight, source.spotlight.clone()),
            scene: std::mem::replace(&mut self.scene, source.scene.clone()),
        };
        self.retained_points += points;
        let previous_stack = std::mem::replace(&mut self.pin_layers, source.pin_layers.clone());
        self.retained_points -= self
            .history
            .record(Entry::document(previous).layered(previous_stack));
        self.revision = self.revision.wrapping_add(1);
        Ok(true)
    }
}
