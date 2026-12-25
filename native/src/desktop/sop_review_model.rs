//! Review transactions store only step metadata. A committed mask is a hard undo boundary.
use super::*;
use std::collections::VecDeque;

const UNDO_DEPTH: usize = 24;
pub(super) const NOTE_LIMIT: usize = 8192;
type Snapshot = (SopDocument, usize);

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Snapshot>,
    redo: VecDeque<Snapshot>,
    pub editing: Option<usize>,
    pub exported: bool,
}

impl ReviewState {
    pub fn step(&self) -> Option<&SopStep> {
        self.doc.steps.get(self.selected)
    }
    pub fn reveal(&mut self) {
        self.scroll = self
            .layout
            .reveal(self.selected, self.doc.steps.len(), self.scroll);
    }
    pub fn enabled(&self, hit: Hit) -> bool {
        if self.busy() {
            return false;
        }
        let len = self.doc.steps.len();
        match hit {
            Hit::Button(Action::Undo) => !self.history.undo.is_empty(),
            Hit::Button(Action::Redo) => !self.history.redo.is_empty(),
            Hit::Button(Action::MergePrev) => self.selected > 0 && self.selected < len,
            Hit::Button(Action::OpenInPin | Action::AutoRedact | Action::Mask) | Hit::Stage => {
                self.preview.current().is_some()
            }
            Hit::Arrow(i, Action::MoveUp) => i > 0 && i < len,
            Hit::Arrow(i, Action::MoveDown) => i + 1 < len,
            Hit::Row(i) => i < len,
            _ => len > 0,
        }
    }
    fn push_undo(&mut self, snap: Snapshot) {
        if self.history.undo.len() == UNDO_DEPTH {
            self.history.undo.pop_front();
        }
        self.history.undo.push_back(snap);
        self.history.redo.clear();
        self.history.exported = false;
        self.history.editing = None;
    }
    pub fn change_field(&mut self, i: usize, value: String) {
        if self.busy() || (i != 0 && self.step().is_none()) {
            return;
        }
        if self.history.editing != Some(i) {
            self.push_undo((self.doc.clone(), self.selected));
            self.history.editing = Some(i);
        }
        match i {
            0 => self.doc.title = value,
            1 => self.doc.steps[self.selected].title = value,
            _ => self.doc.steps[self.selected].note = value,
        }
        self.status = None;
    }
    pub fn select(&mut self, i: usize) {
        self.selected = i.min(self.doc.steps.len().saturating_sub(1));
        self.inspection = Default::default();
        self.mask = false;
        self.history.editing = None;
        self.status = None;
        self.hover = None;
        self.reveal();
    }
    pub fn reorder(&mut self, from: usize, to: usize) {
        let before = (self.doc.clone(), self.selected);
        if self.doc.move_step(from, to) {
            self.push_undo(before);
            self.select(to);
        }
    }
    pub fn relocate(&mut self, x: u32, y: u32) {
        if self.step().is_none() {
            return;
        }
        self.push_undo((self.doc.clone(), self.selected));
        let step = &mut self.doc.steps[self.selected];
        step.click_pt = (x, y);
        step.control_box = None;
        if step.crop_mode == StepCropMode::Focus {
            self.inspection = Default::default();
        }
        self.status = Some("sop-review-relocated");
    }
    pub fn edit(&mut self, a: Action) {
        if !self.enabled(Hit::Button(a)) {
            return;
        }
        let i = self.selected;
        let before = (self.doc.clone(), i);
        match a {
            Action::Undo | Action::Redo => {
                let (src, dst) = if a == Action::Undo {
                    (&mut self.history.undo, &mut self.history.redo)
                } else {
                    (&mut self.history.redo, &mut self.history.undo)
                };
                let Some((doc, idx)) = src.pop_back() else {
                    return;
                };
                dst.push_back(before);
                self.history.exported = false;
                self.doc = doc;
                self.select(idx);
                return;
            }
            Action::ToggleCrop => {
                self.doc.steps[i].crop_mode = self.doc.steps[i].crop_mode.toggle()
            }
            Action::MergePrev => {
                if !self.doc.merge_into_previous(i) {
                    return;
                }
                if self.doc.steps[i - 1]
                    .note
                    .replace('\n', "\r\n")
                    .encode_utf16()
                    .count()
                    > NOTE_LIMIT
                {
                    self.doc = before.0;
                    self.status = Some("sop-review-merge-limit");
                    return;
                }
                self.selected -= 1;
            }
            Action::DeleteStep => {
                self.doc.delete(i);
            }
            _ => return,
        }
        self.push_undo(before);
        self.select(self.selected);
    }
}
