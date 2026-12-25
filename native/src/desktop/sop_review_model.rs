//! History contains captions, geometry and masks, never copies of screenshot pixels.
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

impl History {
    pub(super) fn references(&self, name: &str) -> bool {
        self.undo
            .iter()
            .chain(&self.redo)
            .any(|(doc, _)| doc.steps.iter().any(|s| s.frame_ref == name))
    }
    pub fn initial(doc: &SopDocument) -> Self {
        let mut history = Self::default();
        if doc.steps.iter().any(SopStep::has_masks) {
            let mut clean = doc.clone();
            for step in &mut clean.steps {
                step.clear_masks();
            }
            history.undo.push_back((clean, 0));
        }
        history
    }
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
            Hit::Button(
                Action::ExportLongPng
                | Action::PreviewInline
                | Action::PreviewGuide
                | Action::ExportInlinePng
                | Action::ExportPrint
                | Action::ExportHtml
                | Action::ExportMarkdown
                | Action::DeepEdit
                | Action::OpenInPin,
            ) if self.transfer.pending() => false,
            Hit::Button(Action::Undo) => !self.history.undo.is_empty(),
            Hit::Button(Action::Redo) => !self.history.redo.is_empty(),
            Hit::Button(Action::ClearMasks) => self.step().is_some_and(SopStep::has_masks),
            Hit::Button(Action::OpenInPin | Action::DeepEdit | Action::Mask) | Hit::Stage => {
                self.preview.current().is_some()
            }
            Hit::Arrow(i, Action::MoveUp) => i > 0 && i < len,
            Hit::Arrow(i, Action::MoveDown) => i + 1 < len,
            Hit::Row(i) => i < len,
            _ => len > 0,
        }
    }
    pub(super) fn push_undo(&mut self, snap: Snapshot) {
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
        let serial = if i == 3 && !value.is_empty() {
            if !value.bytes().all(|b| b.is_ascii_digit()) || value.len() > 2 {
                return;
            }
            value.parse::<u8>().ok().filter(|n| *n > 0)
        } else {
            None
        };
        if i == 3 && self.doc.steps[self.selected].serial == serial {
            return;
        }
        if self.history.editing != Some(i) {
            self.push_undo((self.doc.clone(), self.selected));
            self.history.editing = Some(i);
        }
        match i {
            0 => self.doc.title = value,
            1 => {
                let step = &mut self.doc.steps[self.selected];
                step.title = value;
                step.original_title = None;
            }
            3 => self.doc.steps[self.selected].serial = serial,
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
    pub fn edit_mask(&mut self, area: SopRect, remove: bool) {
        let before = (self.doc.clone(), self.selected);
        let step = &mut self.doc.steps[self.selected];
        if remove {
            let Some(i) = step.masks.iter().rposition(|r| {
                (r.x..r.right()).contains(&area.x) && (r.y..r.bottom()).contains(&area.y)
            }) else {
                return;
            };
            step.masks.remove(i);
            if step.masks.is_empty() {
                step.clear_masks();
            }
        } else if !step.add_mask(area) {
            if step.masks.len() >= otter_core::sop_document::MAX_MASKS {
                self.status = Some("sop-review-mask-limit");
            }
            return;
        }
        self.push_undo(before);
        self.status = None;
    }
    pub fn relocate(&mut self, x: u32, y: u32, control: Option<SopRect>) {
        if self.step().is_none() {
            return;
        }
        self.push_undo((self.doc.clone(), self.selected));
        let step = &mut self.doc.steps[self.selected];
        step.click_pt = (x, y);
        step.marked = true;
        step.control_box = control;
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
            Action::ClearMasks => self.doc.steps[i].clear_masks(),
            Action::DeleteStep => {
                self.doc.delete(i);
            }
            _ => return,
        }
        self.push_undo(before);
        self.select(self.selected);
    }
}
