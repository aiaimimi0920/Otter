//! State tracking for switches, segment groups, and nested-modal protection in egress dialogs.
use super::modal_shell;
use super::pin_egress_dialog::{Item, Kind};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::HWND;

pub(super) struct SegmentGroup {
    pub group: u16,
    pub ids: Vec<u16>,
    pub selected: usize,
}

#[repr(C)]
pub(super) struct Header {
    checks: RefCell<Vec<(u16, bool)>>,
    segments: RefCell<Vec<SegmentGroup>>,
    pub nested_modal: Cell<bool>,
    pub status_error: Cell<bool>,
    edits: Vec<i32>,
    combos: Vec<i32>,
    buttons: Vec<i32>,
}

#[repr(C)]
pub(super) struct Slot<P> {
    pub header: Header,
    pub panel: RefCell<P>,
}

impl Header {
    pub(super) fn from_items(shared: &[Item], specific: &[Item]) -> Self {
        let mut checks = Vec::new();
        let mut segments: Vec<SegmentGroup> = Vec::new();
        let mut edits = Vec::new();
        let mut combos = Vec::new();
        let mut buttons = Vec::new();
        for item in shared.iter().chain(specific) {
            match item.kind {
                Kind::Static => {}
                Kind::Edit => edits.push(item.id.into()),
                Kind::Combo => combos.push(item.id.into()),
                Kind::Button if item.id != modal_shell::CLOSE_ID => buttons.push(item.id.into()),
                Kind::Button => {}
                Kind::Check => {
                    buttons.push(item.id.into());
                    checks.push((item.id, false));
                }
                Kind::Segment(group) => {
                    buttons.push(item.id.into());
                    if let Some(entry) = segments.iter_mut().find(|s| s.group == group) {
                        entry.ids.push(item.id);
                    } else {
                        segments.push(SegmentGroup {
                            group,
                            ids: vec![item.id],
                            selected: 0,
                        });
                    }
                }
            }
        }
        Self {
            checks: RefCell::new(checks),
            segments: RefCell::new(segments),
            nested_modal: Cell::new(false),
            status_error: Cell::new(false),
            edits,
            combos,
            buttons,
        }
    }
    pub(super) fn check_state(&self, id: u16) -> Option<bool> {
        self.checks
            .borrow()
            .iter()
            .find(|(cid, _)| *cid == id)
            .map(|(_, on)| *on)
    }
    pub(super) fn set_check(&self, id: u16, on: bool) -> bool {
        let mut checks = self.checks.borrow_mut();
        let Some((_, state)) = checks.iter_mut().find(|(cid, _)| *cid == id) else {
            return false;
        };
        *state = on;
        true
    }
    pub(super) fn toggle_check(&self, id: u16) -> bool {
        let mut checks = self.checks.borrow_mut();
        let Some((_, state)) = checks.iter_mut().find(|(cid, _)| *cid == id) else {
            return false;
        };
        *state = !*state;
        true
    }
    pub(super) fn segment_active(&self, id: u16) -> Option<bool> {
        self.segments.borrow().iter().find_map(|s| {
            s.ids
                .iter()
                .position(|cid| *cid == id)
                .map(|i| i == s.selected)
        })
    }
    pub(super) fn segment_index(&self, group: u16) -> Option<usize> {
        self.segments
            .borrow()
            .iter()
            .find(|s| s.group == group)
            .map(|s| s.selected)
    }
    pub(super) fn set_segment(&self, group: u16, index: usize) -> Vec<u16> {
        let mut segments = self.segments.borrow_mut();
        let Some(entry) = segments
            .iter_mut()
            .find(|s| s.group == group)
            .filter(|e| !e.ids.is_empty())
        else {
            return Vec::new();
        };
        entry.selected = index.min(entry.ids.len() - 1);
        entry.ids.clone()
    }
    pub(super) fn click_segment(&self, id: u16) -> Vec<u16> {
        let mut segments = self.segments.borrow_mut();
        let Some(entry) = segments.iter_mut().find(|s| s.ids.contains(&id)) else {
            return Vec::new();
        };
        if let Some(pos) = entry.ids.iter().position(|cid| *cid == id) {
            entry.selected = pos;
        }
        entry.ids.clone()
    }
    pub(super) unsafe fn install(&self, hwnd: HWND) -> windows::core::Result<()> {
        super::strip_theme::modeless::attach(hwnd)?;
        modal_shell::install(hwnd, &self.edits, &self.combos, &self.buttons)?;
        let groups: Vec<Vec<i32>> = self
            .segments
            .borrow()
            .iter()
            .map(|g| g.ids.iter().map(|&id| i32::from(id)).collect())
            .collect();
        let refs: Vec<&[i32]> = groups.iter().map(Vec::as_slice).collect();
        modal_shell::segments::register(hwnd, &refs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn egress_dialog_header_tracks_segments_and_switches() {
        let specific = [
            Item::combo(120, [0; 4]),
            Item::segment(121, 126, [0; 4], "a"),
            Item::segment(121, 127, [0; 4], "b"),
            Item::segment(121, 128, [0; 4], "c"),
            Item::check(122, [0; 4], "ocr"),
            Item::edit(123, [0; 4]),
        ];
        let h = Header::from_items(&[], &specific);
        assert_eq!(h.segment_index(121), Some(0));
        assert_eq!(h.segment_active(126), Some(true));
        assert_eq!(h.segment_active(127), Some(false));
        assert_eq!(h.click_segment(128), vec![126, 127, 128]);
        assert_eq!(h.segment_index(121), Some(2));
        assert_eq!(h.set_segment(121, 99), vec![126, 127, 128]);
        assert_eq!(h.segment_index(121), Some(2));
        assert!(h.toggle_check(122));
        assert_eq!(h.check_state(122), Some(true));
    }
}
