//! Per-pin bounded rulers: committed geometry survives mode exits, never source replacement.
use crate::editor::{DocumentStamp, Editor};
use otter_core::pixel_rulers::{Kind, Mark, Point, Visibility, LIMIT};
use std::cell::RefCell;

pub(super) struct Draft {
    pub mark: Mark,
    pub replace: Option<usize>,
    pub handle: usize,
    pub active: bool,
    pub second: bool,
    pub invalid: bool,
    pub geometry: super::geometry::Geometry,
    pub stamp: super::display_snapshot::Stamp,
}
#[derive(Default)]
pub(in crate::desktop) struct List {
    pub kind: Kind,
    pub visibility: Visibility,
    pub single: bool,
    pub marks: Vec<Mark>,
    pub(super) draft: Option<Draft>,
    source: Option<(DocumentStamp, (u32, u32))>,
    pub overlay_revision: u64,
    pub output_revision: u64,
    pub(super) cache: RefCell<Option<(u64, crate::ui_text::DisplayLanguage, Editor)>>,
    pub(super) effects: RefCell<super::super::effect_cache::Cache>,
}
impl List {
    pub(in crate::desktop) fn has_draft(&self) -> bool {
        self.draft.is_some()
    }
    #[cfg(test)]
    pub(in crate::desktop) fn draft_mark(&self) -> Option<&Mark> {
        self.draft.as_ref().map(|d| &d.mark)
    }
    pub fn options(&self) -> crate::app_settings_document::RulerOptions {
        crate::app_settings_document::RulerOptions {
            kind: self.kind,
            visibility: self.visibility,
            single: self.single,
        }
    }
    pub fn apply_options(&mut self, options: crate::app_settings_document::RulerOptions) {
        self.kind = options.kind;
        self.single = options.single;
        self.set_visibility(options.visibility);
    }
    pub fn set_visibility(&mut self, next: Visibility) {
        if self.visibility == next {
            return;
        }
        if (self.visibility == Visibility::Export) != (next == Visibility::Export) {
            self.output_revision = self.output_revision.wrapping_add(1);
        }
        self.visibility = next;
        self.overlay_changed();
    }
    pub fn current(&self, editor: &Editor) -> bool {
        self.source.as_ref().is_some_and(|(stamp, size)| {
            stamp.same_document(editor) && editor.layers().is_some_and(|l| l.size == *size)
        })
    }
    pub fn bind(&mut self, editor: &Editor) {
        if !self.current(editor) {
            self.cancel();
            if !self.marks.is_empty() {
                self.marks.clear();
                self.marks_changed();
            }
            self.source = editor.layers().map(|l| (editor.document_stamp(), l.size));
        }
    }
    pub(super) fn overlay_changed(&mut self) {
        self.overlay_revision = self.overlay_revision.wrapping_add(1);
        *self.cache.get_mut() = None;
        *self.effects.get_mut() = Default::default();
    }
    pub fn marks_changed(&mut self) {
        if self.visibility == Visibility::Export {
            self.output_revision = self.output_revision.wrapping_add(1);
        }
        self.overlay_changed();
    }
    pub fn cancel(&mut self) -> bool {
        let Some(draft) = self.draft.take() else {
            return false;
        };
        self.overlay_changed();
        draft.active
    }
    pub fn visible(&self, enabled: bool) -> bool {
        enabled || (self.visibility != Visibility::Measuring && !self.marks.is_empty())
    }
    pub fn top(&self, p: Point, tolerance: f64) -> Option<usize> {
        self.marks
            .iter()
            .rposition(|m| m.hit_line(p, tolerance) || super::render::hit_label(m, p))
    }
    pub fn handle(&self, p: Point, tolerance: f64) -> Option<(usize, usize)> {
        self.marks.iter().enumerate().rev().find_map(|(i, m)| {
            (0..m.count())
                .find(|&j| otter_core::pixel_rulers::distance(p, m.points[j]) <= tolerance)
                .map(|j| (i, j))
        })
    }
    pub fn commit(&mut self) {
        let Some(d) = self.draft.take() else { return };
        if !d.invalid && d.mark.valid() {
            if let Some(i) = d.replace {
                if self.marks[i] != d.mark {
                    self.marks[i] = d.mark;
                    self.marks_changed();
                    return;
                }
            } else if (self.single || self.marks.len() < LIMIT)
                && !(self.single && self.marks.as_slice() == std::slice::from_ref(&d.mark))
            {
                if self.single {
                    self.marks.clear();
                }
                self.marks.push(d.mark);
                self.marks_changed();
                return;
            }
        }
        // A degenerate new mark or unchanged handle drag only removes its preview.
        self.overlay_changed();
    }
    pub fn items(&self) -> impl Iterator<Item = &Mark> {
        self.marks
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                !self
                    .draft
                    .as_ref()
                    .is_some_and(|d| !d.invalid && d.replace == Some(*i))
            })
            .map(|(_, m)| m)
            .chain(self.draft.as_ref().filter(|d| !d.invalid).map(|d| &d.mark))
    }
}
