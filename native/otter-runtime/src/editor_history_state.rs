//! Toolbars read actual bounded-history availability, never inferring undo/redo from clicks or annotation counts.
impl super::Editor {
    pub fn layer_pair_marker(&self, redo: bool) -> Option<std::sync::Weak<()>> {
        self.history.next_pair(redo).map(std::sync::Arc::downgrade)
    }
    pub fn retains_layer_pair(&self, marker: &std::sync::Weak<()>) -> bool {
        self.history.retains_pair(marker)
    }
    pub fn undo(&mut self) -> bool {
        self.history_step(false, false)
    }
    pub fn redo(&mut self) -> bool {
        self.history_step(true, false)
    }

    fn history_step(&mut self, redo: bool, paired: bool) -> bool {
        self.pending_pin = None;
        if self.draft.is_some() {
            return !redo && !paired && self.cancel();
        }
        if self.history.next_pair(redo).is_some() != paired {
            return false;
        }
        let target = crate::edit_history::Target {
            elements: &mut self.elements,
            serial_count: &mut self.serial_count,
            raster: &mut self.raster,
            pin_layers: &mut self.pin_layers,
            crop: &mut self.crop,
            logical_size: &mut self.logical_size,
            mirror: &mut self.mirror,
            pending_pin: &mut self.pending_pin,
            spotlight: &mut self.spotlight,
            scene: &mut self.scene,
        };
        let changed = if redo {
            self.history.redo(target)
        } else {
            self.history.undo(target)
        };
        if changed {
            self.reconcile_scene_tree();
            self.commit_history_step(redo);
        }
        changed
    }

    pub fn paired_history(&self, redo: bool) -> bool {
        self.history.next_pair(redo).is_some()
    }

    pub fn paired_with(&self, other: &Self, redo: bool) -> bool {
        self.history
            .next_pair(redo)
            .zip(other.history.next_pair(redo))
            .is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b))
    }

    /// Cursor and identity checks precede the two infallible, allocation-free document swaps.
    pub fn step_pair(&mut self, other: &mut Self, redo: bool) -> bool {
        if self.draft.is_some() || other.draft.is_some() || !self.paired_with(other, redo) {
            return false;
        }
        let left = self.history_step(redo, true);
        let right = other.history_step(redo, true);
        debug_assert!(left && right);
        left && right
    }
    pub fn history_state(&self) -> (bool, bool) {
        if self.draft.is_some() {
            (false, false)
        } else {
            self.history.availability()
        }
    }
}
