//! Left-rail + full-height 3-column thumbnail tray pin-groups flyout model (`474×390` DIP):
//! clicking groups previews multi-group combinations without touching the desktop until "Apply",
//! while top-right "×" stages a reversible group deletion and double-clicking renames inline.
use crate::win_prelude::foundation::*;
use crate::{image_thumbnail::Thumbnail, workspace_id::UnitId};
use std::time::Instant;

#[path = "tray_groups_flyout_input.rs"]
mod input;

pub(in crate::desktop) const PANEL_WIDTH: i32 = 474;
pub(in crate::desktop) const PANEL_HEIGHT: i32 = 390;
pub(in crate::desktop) const RAIL_WIDTH: i32 = 142;
pub(in crate::desktop) const RAIL_TOP_H: i32 = 36;
pub(in crate::desktop) const RAIL_APPLY_Y: i32 = 350;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum GroupFilterId {
    Ungrouped,
    Group(UnitId),
}

impl GroupFilterId {
    pub fn is_ungrouped(&self) -> bool {
        matches!(self, Self::Ungrouped)
    }

    pub fn custom_id(&self) -> Option<&UnitId> {
        match self {
            Self::Ungrouped => None,
            Self::Group(id) => Some(id),
        }
    }
}

#[derive(Clone)]
pub(in crate::desktop) struct GroupTab {
    pub id: GroupFilterId,
    pub name: String,
    pub color: u32,
    pub count: usize,
}

#[derive(Clone)]
pub(in crate::desktop) struct PinCard {
    pub unit_id: UnitId,
    pub group_id: Option<UnitId>,
    pub group_color: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub is_live: bool,
    pub thumb: Option<Thumbnail>,
}

#[derive(Clone, Default)]
pub(in crate::desktop) struct GroupSnapshot {
    pub groups: Vec<GroupTab>,
    pub deleted: Option<String>,
    /// Empty means the desktop currently shows all pins (All).
    pub desktop_active: Vec<GroupFilterId>,
    pub pins: Vec<PinCard>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum GroupAction {
    /// Commit the selected preview groups to the desktop (empty = show all).
    ApplyVisibleGroups(Vec<GroupFilterId>),
    /// Immediately cycle single-group desktop visibility (same as Ctrl+`).
    CycleDesktop,
    /// Inline-rename a custom group without closing the flyout.
    RenameGroup {
        id: UnitId,
        name: String,
    },
    FocusPin(UnitId),
    RemovePin {
        unit: UnitId,
        group: UnitId,
    },
    DeleteGroup(UnitId),
    UndoDelete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum DeferredGroupAction {
    FocusPin(UnitId),
}

pub(in crate::desktop) enum GroupOutcome {
    Refresh {
        snapshot: GroupSnapshot,
        sync_preview: bool,
    },
    Defer(DeferredGroupAction),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum GroupHit {
    All,
    Cycle,
    Group(usize),
    DeleteGroup(usize),
    UndoDelete,
    Apply,
    Revert,
    Card(usize),
    RemovePin(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum ScrollAxis {
    Rail,
    Grid,
}

#[derive(Clone, Copy)]
pub(in crate::desktop) struct ScrollBar {
    pub hit_track: RECT,
    pub thumb: RECT,
    pub max_scroll: i32,
    pub travel_px: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desktop) struct InlineEdit {
    pub group_id: UnitId,
    pub original: String,
    pub text: String,
    pub select_all: bool,
    pub high_surrogate: Option<u16>,
}

#[derive(Clone, Debug)]
pub(super) struct LastGroupClick {
    pub group_id: GroupFilterId,
    pub point: POINT,
    pub at: Instant,
    pub was_selected: bool,
}

pub(in crate::desktop) struct GroupModel {
    pub dpi: u32,
    pub snapshot: GroupSnapshot,
    /// Empty means previewing All; non-empty previews the union of these groups.
    pub preview_selected: Vec<GroupFilterId>,
    pub visible_pins: Vec<usize>,
    pub rail_scroll: i32,
    pub scroll: i32,
    rail_wheel: i32,
    wheel: i32,
    pub hot: Option<GroupHit>,
    pressed: Option<GroupHit>,
    pub scroll_hot: Option<ScrollAxis>,
    pub scroll_drag: Option<(ScrollAxis, i32, i32)>,
    pub editing: Option<InlineEdit>,
    last_click: Option<LastGroupClick>,
    undo_selection: Option<(usize, GroupFilterId)>,
}

impl Default for GroupModel {
    fn default() -> Self {
        Self {
            dpi: 96,
            snapshot: GroupSnapshot::default(),
            preview_selected: Vec::new(),
            visible_pins: Vec::new(),
            rail_scroll: 0,
            scroll: 0,
            rail_wheel: 0,
            wheel: 0,
            hot: None,
            pressed: None,
            scroll_hot: None,
            scroll_drag: None,
            editing: None,
            last_click: None,
            undo_selection: None,
        }
    }
}

pub(super) fn inside_rect(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

impl GroupModel {
    pub fn px(&self, v: i32) -> i32 {
        (v * self.dpi.max(48) as i32 + 48) / 96
    }

    pub fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: self.px(x),
            right: self.px(x + w),
            top: self.px(y),
            bottom: self.px(y + h),
        }
    }

    pub fn is_preview_all(&self) -> bool {
        self.preview_selected.is_empty()
    }

    pub fn is_preview_selected(&self, id: &GroupFilterId) -> bool {
        self.preview_selected.contains(id)
    }

    pub fn is_desktop_live(&self, id: &GroupFilterId) -> bool {
        self.snapshot.desktop_active.contains(id)
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn is_dirty(&self) -> bool {
        if self.preview_selected.len() != self.snapshot.desktop_active.len() {
            return true;
        }
        !self
            .preview_selected
            .iter()
            .all(|id| self.snapshot.desktop_active.contains(id))
    }

    pub fn apply_snapshot(&mut self, snapshot: GroupSnapshot, sync_preview: bool) {
        if snapshot.deleted.is_none() {
            self.undo_selection = None;
        }
        self.snapshot = snapshot;
        if sync_preview {
            self.preview_selected = self.snapshot.desktop_active.clone();
            self.scroll = 0;
        } else {
            self.preview_selected
                .retain(|id| self.snapshot.groups.iter().any(|g| g.id == *id));
        }
        if let Some(edit) = &self.editing {
            if !self
                .snapshot
                .groups
                .iter()
                .any(|g| g.id.custom_id() == Some(&edit.group_id))
            {
                self.editing = None;
            }
        }
        self.rebuild_visible_pins();
        self.clamp_scrolls();
        self.pressed = None;
        self.scroll_drag = None;
    }

    pub(super) fn rebuild_visible_pins(&mut self) {
        self.visible_pins = if self.preview_selected.is_empty() {
            (0..self.snapshot.pins.len()).collect()
        } else {
            self.snapshot
                .pins
                .iter()
                .enumerate()
                .filter_map(|(i, pin)| {
                    let target = match &pin.group_id {
                        Some(gid) => GroupFilterId::Group(gid.clone()),
                        None => GroupFilterId::Ungrouped,
                    };
                    self.preview_selected.contains(&target).then_some(i)
                })
                .collect()
        };
    }

    pub fn rail_bottom(&self) -> i32 {
        RAIL_APPLY_Y
            - if self.snapshot.deleted.is_some() {
                32
            } else {
                0
            }
    }
    pub fn undo_rect(&self) -> RECT {
        self.rect(5, self.rail_bottom() + 2, 132, 28)
    }

    pub fn rail_rows(&self) -> impl Iterator<Item = (usize, RECT)> + '_ {
        let row_w = if self.rail_scrollbar().is_some() {
            124
        } else {
            130
        };
        let top_px = self.px(RAIL_TOP_H);
        let bottom_px = self.px(self.rail_bottom());
        self.snapshot
            .groups
            .iter()
            .enumerate()
            .map(move |(idx, _)| {
                let y = RAIL_TOP_H + 5 + idx as i32 * 31 - self.rail_scroll;
                (idx, self.rect(6, y, row_w, 28))
            })
            .filter(move |(_, r)| r.bottom > top_px && r.top < bottom_px)
    }

    pub fn group_delete_button(&self, row_rect: RECT) -> RECT {
        let sz = self.px(13);
        let pad = self.px(2);
        RECT {
            left: row_rect.right - pad - sz,
            top: row_rect.top + pad,
            right: row_rect.right - pad,
            bottom: row_rect.top + pad + sz,
        }
    }

    pub fn group_delete_button_for(&self, idx: usize, row_rect: RECT) -> Option<RECT> {
        (!self.snapshot.groups.get(idx)?.id.is_ungrouped())
            .then(|| self.group_delete_button(row_rect))
    }

    pub fn apply_button_rect(&self) -> RECT {
        if self.is_dirty() {
            self.rect(38, 357, 98, 27)
        } else {
            self.rect(6, 357, 130, 27)
        }
    }

    pub fn revert_button_rect(&self) -> Option<RECT> {
        self.is_dirty().then(|| self.rect(6, 357, 27, 27))
    }

    pub fn grid(&self) -> impl Iterator<Item = (usize, RECT)> + '_ {
        let first = ((self.scroll - 7) / 94).max(0) as usize * 3;
        self.visible_pins
            .iter()
            .enumerate()
            .skip(first)
            .take(18)
            .map(|(slot, &pin_idx)| {
                (
                    pin_idx,
                    self.rect(
                        RAIL_WIDTH + 8 + (slot % 3) as i32 * 105,
                        7 + (slot / 3) as i32 * 94 - self.scroll,
                        100,
                        88,
                    ),
                )
            })
            .filter(|(_, r)| r.bottom > 0 && r.top < self.px(PANEL_HEIGHT))
    }

    pub fn card_remove_button(&self, card_rect: RECT, pin_idx: usize) -> Option<RECT> {
        if self.is_preview_all() {
            return None;
        }
        self.snapshot.pins.get(pin_idx)?.group_id.as_ref()?;
        let d = self.px(19);
        let pad = self.px(4);
        Some(RECT {
            left: card_rect.right - pad - d,
            top: card_rect.top + pad,
            right: card_rect.right - pad,
            bottom: card_rect.top + pad + d,
        })
    }

    pub fn rail_scrollbar(&self) -> Option<ScrollBar> {
        let view_dip = self.rail_bottom() - RAIL_TOP_H;
        let content_dip = if self.snapshot.groups.is_empty() {
            0
        } else {
            10 + self.snapshot.groups.len() as i32 * 31 - 3
        };
        if content_dip <= view_dip {
            return None;
        }
        let max_scroll = (content_dip - view_dip).max(1);
        let track_top = self.px(RAIL_TOP_H + 4);
        let track_bottom = self.px(self.rail_bottom() - 4);
        let track_h = (track_bottom - track_top).max(1);
        let min_thumb = self.px(22).min(track_h);
        let thumb_h = ((i64::from(view_dip) * i64::from(track_h)) / i64::from(content_dip))
            .clamp(i64::from(min_thumb), i64::from(track_h)) as i32;
        let travel_px = (track_h - thumb_h).max(0);
        let offset_px = ((i64::from(self.rail_scroll.clamp(0, max_scroll)) * i64::from(travel_px))
            / i64::from(max_scroll)) as i32;
        Some(ScrollBar {
            hit_track: RECT {
                left: self.px(RAIL_WIDTH - 9),
                top: self.px(RAIL_TOP_H),
                right: self.px(RAIL_WIDTH),
                bottom: self.px(self.rail_bottom()),
            },
            thumb: RECT {
                left: self.px(RAIL_WIDTH - 6),
                top: track_top + offset_px,
                right: self.px(RAIL_WIDTH - 3),
                bottom: track_top + offset_px + thumb_h,
            },
            max_scroll,
            travel_px,
        })
    }

    pub fn grid_scrollbar(&self) -> Option<ScrollBar> {
        let rows = self.visible_pins.len().div_ceil(3) as i32;
        let content_h = if rows == 0 { 0 } else { 14 + rows * 94 - 6 };
        if content_h <= PANEL_HEIGHT {
            return None;
        }
        let max_scroll = (content_h - PANEL_HEIGHT).max(1);
        let track_top = self.px(6);
        let track_bottom = self.px(PANEL_HEIGHT - 6);
        let track_h = (track_bottom - track_top).max(1);
        let min_thumb = self.px(24).min(track_h);
        let thumb_h = ((i64::from(PANEL_HEIGHT) * i64::from(track_h)) / i64::from(content_h))
            .clamp(i64::from(min_thumb), i64::from(track_h)) as i32;
        let travel_px = (track_h - thumb_h).max(0);
        let offset_px = ((i64::from(self.scroll.clamp(0, max_scroll)) * i64::from(travel_px))
            / i64::from(max_scroll)) as i32;
        Some(ScrollBar {
            hit_track: RECT {
                left: self.px(PANEL_WIDTH - 9),
                top: 0,
                right: self.px(PANEL_WIDTH),
                bottom: self.px(PANEL_HEIGHT),
            },
            thumb: RECT {
                left: self.px(PANEL_WIDTH - 7),
                top: track_top + offset_px,
                right: self.px(PANEL_WIDTH - 3),
                bottom: track_top + offset_px + thumb_h,
            },
            max_scroll,
            travel_px,
        })
    }

    pub(super) fn clamp_scrolls(&mut self) {
        let view_dip = self.rail_bottom() - RAIL_TOP_H;
        let rail_content = if self.snapshot.groups.is_empty() {
            0
        } else {
            10 + self.snapshot.groups.len() as i32 * 31 - 3
        };
        self.rail_scroll = self.rail_scroll.clamp(0, (rail_content - view_dip).max(0));
        let rows = self.visible_pins.len().div_ceil(3) as i32;
        let grid_content = if rows == 0 { 0 } else { 14 + rows * 94 - 6 };
        self.scroll = self.scroll.clamp(0, (grid_content - PANEL_HEIGHT).max(0));
    }

    pub fn scrollbar_for(&self, axis: ScrollAxis) -> Option<ScrollBar> {
        match axis {
            ScrollAxis::Rail => self.rail_scrollbar(),
            ScrollAxis::Grid => self.grid_scrollbar(),
        }
    }

    pub fn release_capture_state(&mut self) {
        self.scroll_drag = None;
        self.pressed = None;
        self.scroll_hot = None;
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "tray_groups_flyout_tests.rs"]
mod tests;
