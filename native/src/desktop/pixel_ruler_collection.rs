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
    pub revision: u64,
    pub(super) cache: RefCell<Option<(u64, crate::ui_text::DisplayLanguage, Editor)>>,
    pub(super) effects: RefCell<super::super::effect_cache::Cache>,
}
impl List {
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
        self.visibility = options.visibility;
        self.single = options.single;
        self.changed();
    }
    pub fn current(&self, editor: &Editor) -> bool {
        self.source.as_ref().is_some_and(|(stamp, size)| {
            stamp.same_document(editor) && editor.layers().is_some_and(|l| l.size == *size)
        })
    }
    pub fn bind(&mut self, editor: &Editor) {
        if !self.current(editor) {
            self.marks.clear();
            self.draft = None;
            self.source = editor.layers().map(|l| (editor.document_stamp(), l.size));
            self.changed();
        }
    }
    pub fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        *self.cache.get_mut() = None;
        *self.effects.get_mut() = Default::default();
    }
    pub fn cancel(&mut self) -> bool {
        let active = self.draft.take().is_some_and(|d| d.active);
        self.changed();
        active
    }
    pub fn visible(&self, enabled: bool) -> bool {
        enabled || (self.visibility != Visibility::Measuring && !self.marks.is_empty())
    }
    pub fn top(&self, p: Point, tolerance: f64) -> Option<usize> {
        self.marks.iter().rposition(|m| m.hit(p, tolerance))
    }
    pub fn handle(&self, p: Point, tolerance: f64) -> Option<(usize, usize)> {
        self.marks.iter().enumerate().rev().find_map(|(i, m)| {
            (0..m.count())
                .find(|&j| otter_core::pixel_rulers::distance(p, m.points[j]) <= tolerance)
                .map(|j| (i, j))
        })
    }
    pub fn commit(&mut self) {
        if let Some(d) = self.draft.take().filter(|d| !d.invalid && d.mark.valid()) {
            if let Some(i) = d.replace {
                self.marks[i] = d.mark;
            } else if self.single || self.marks.len() < LIMIT {
                if self.single {
                    self.marks.clear();
                }
                self.marks.push(d.mark);
            }
        }
        self.changed();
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
