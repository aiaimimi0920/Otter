//! An editable stack and the committed composite enter and leave history together.
//! Public export snapshots intentionally have no detachable planes.
use super::*;
use crate::{
    erase_layers::Layers,
    pin_layers::{Edit, LayerError, LayerStack},
    pixels::Pixels,
};

pub struct Prepared {
    source: DocumentStamp,
    candidate: Editor,
}

/// Private fields bind a validated stack to its immutable composite. Holding
/// the same pixel owner prevents in-place changes while the proof exists.
pub struct RestoredPinLayers {
    stack: LayerStack,
    composite: Pixels,
}

impl RestoredPinLayers {
    pub fn compose(stack: LayerStack, stop: impl Fn() -> bool) -> Result<Self, LayerError> {
        let composite = stack.compose(&stop)?;
        if stop() {
            return Err(LayerError::Cancelled);
        }
        Ok(Self { stack, composite })
    }

    pub fn composite(&self) -> &Pixels {
        &self.composite
    }
}

impl Editor {
    pub fn pin_layers(&self) -> Option<&LayerStack> {
        self.pin_layers.as_deref()
    }

    /// Selection is a view change, not a document edit. Neither selection nor
    /// layer labels/locks require rasterization or another full-size bitmap.
    pub fn edit_pin_metadata(&mut self, edit: Edit) -> Result<(), LayerError> {
        if self.draft.is_some()
            || !matches!(edit, Edit::Select(_) | Edit::Rename(_) | Edit::ToggleLock)
        {
            return Err(LayerError::Invalid);
        }
        let stack = self.pin_layers.as_ref().ok_or(LayerError::Invalid)?;
        let select = matches!(edit, Edit::Select(_));
        let next = stack.edited(edit)?;
        if select {
            if next.selected != stack.selected {
                self.pin_layers = Some(Box::new(next));
                self.revision = self.revision.wrapping_add(1);
                self.presentation_revision = self.presentation_revision.wrapping_add(1);
            }
        } else {
            let mut candidate = self.session_snapshot();
            candidate.pin_layers = Some(Box::new(next));
            if self.adopt_snapshot(self.revision(), &candidate) != Ok(true) {
                return Err(LayerError::Budget);
            }
        }
        Ok(())
    }

    pub fn session_snapshot(&self) -> Self {
        let mut snapshot = self.export_snapshot();
        snapshot.pin_layers = self.pin_layers.clone();
        snapshot
    }

    fn pin_restore_base(&self, size: (u32, u32)) -> Result<&Pixels, EditError> {
        if self.pin_layers.is_some() || !self.history.is_empty() || self.draft.is_some() {
            return Err(EditError::InvalidPoint);
        }
        let raster = self.raster.as_ref().ok_or(EditError::InvalidPoint)?;
        if raster.size != size {
            return Err(EditError::InvalidPoint);
        }
        Ok(&raster.base)
    }

    /// Only the exact grid and storage emitted by the restore worker qualify.
    /// Independent pixel owners must use the full comparison below.
    pub fn restore_verified_pin_layers(
        &mut self,
        proof: &RestoredPinLayers,
    ) -> Result<(), EditError> {
        let base = self.pin_restore_base(proof.stack.size)?;
        if !base.same_storage(&proof.composite) {
            return Err(EditError::InvalidPoint);
        }
        self.pin_layers = Some(Box::new(proof.stack.clone()));
        Ok(())
    }

    pub fn restore_pin_layers(&mut self, stack: LayerStack) -> Result<(), EditError> {
        let expected = self.pin_restore_base(stack.size)?;
        let base = stack.compose(|| false).map_err(|e| match e {
            LayerError::Budget => EditError::BudgetExceeded,
            _ => EditError::InvalidPoint,
        })?;
        if &base != expected {
            return Err(EditError::InvalidPoint);
        }
        self.pin_layers = Some(Box::new(stack));
        Ok(())
    }

    pub fn can_commit_layers(&self, plan: &Prepared) -> bool {
        self.draft.is_none() && plan.source.matches(self)
    }

    pub fn commit_pin_layers(&mut self, mut plan: Prepared) -> bool {
        if !self.can_commit_layers(&plan) {
            return false;
        }
        if self.crop.is_none() && self.layers().is_some_and(|r| r.size == plan.preview().size) {
            plan.candidate.logical_size = self.logical_size;
        }
        // Prepared always owns a raster-only document. No additional point budget is needed.
        self.adopt_snapshot(self.revision(), &plan.candidate) == Ok(true)
    }

    pub fn commit_pin_transfer(
        &mut self,
        left: Prepared,
        other: &mut Self,
        right: Prepared,
    ) -> bool {
        if !self.can_commit_layers(&left) || !other.can_commit_layers(&right) {
            return false;
        }
        let pair = std::sync::Arc::new(());
        let a = self.commit_pin_layers(left);
        let b = other.commit_pin_layers(right);
        assert!(a && b, "admitted layer snapshots must remain committable");
        self.history.set_pair(pair.clone());
        other.history.set_pair(pair);
        true
    }
}

impl Prepared {
    /// Can be computed on a worker from an owned stack and a frozen document stamp.
    pub fn compose(
        source: DocumentStamp,
        stack: LayerStack,
        stop: impl Fn() -> bool,
    ) -> Result<Self, LayerError> {
        let base = stack.compose(stop)?;
        let mut candidate = Editor::with_layers(Layers {
            size: stack.size,
            base,
            annotations: None,
            annotation_size: None,
        })
        .map_err(|_| LayerError::Invalid)?;
        candidate.pin_layers = Some(Box::new(stack));
        Ok(Self { source, candidate })
    }
    pub fn preview(&self) -> &Layers {
        self.candidate.raster.as_ref().unwrap()
    }
    pub fn into_new_document(self) -> Editor {
        self.candidate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack() -> LayerStack {
        LayerStack::from_base((1, 2), [2, 4, 6, 255].repeat(2).into(), "底图".into()).unwrap()
    }

    fn editor(size: (u32, u32), base: Pixels) -> Editor {
        Editor::with_layers(Layers {
            size,
            base,
            annotations: None,
            annotation_size: None,
        })
        .unwrap()
    }

    #[test]
    fn pin_layer_restore_proof_requires_the_original_grid_and_storage() {
        let proof = RestoredPinLayers::compose(stack(), || false).unwrap();
        let pixels = proof.composite();
        let mut copy = editor((1, 2), pixels.to_vec().into());
        let mut reshaped = editor((2, 1), pixels.clone());
        for rejected in [&mut copy, &mut reshaped] {
            assert_eq!(
                rejected.restore_verified_pin_layers(&proof),
                Err(EditError::InvalidPoint)
            );
            assert!(rejected.pin_layers().is_none());
            assert!(!rejected.undo());
        }
        // An independent owner still qualifies through the generic comparison.
        copy.restore_pin_layers(stack()).unwrap();
        let mut restored = editor((1, 2), pixels.clone());
        restored.restore_verified_pin_layers(&proof).unwrap();
        assert!(restored.layers().unwrap().base.same_storage(pixels));
        assert_eq!(restored.pin_layers().unwrap().selected, 1);
        assert!(restored.restore_verified_pin_layers(&proof).is_err());
        assert!(!restored.undo());
    }

    #[test]
    fn pin_layer_restore_cancellation_during_composition_never_issues_proof() {
        let checks = std::cell::Cell::new(0);
        let result = RestoredPinLayers::compose(stack(), || {
            checks.set(checks.get() + 1);
            checks.get() == 3
        });
        assert!(matches!(result, Err(LayerError::Cancelled)));
    }
}
