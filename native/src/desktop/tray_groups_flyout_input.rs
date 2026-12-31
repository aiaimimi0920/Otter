//! Hit-testing, wheel/scrollbar routing, direct multi-group preview toggling, double-click
//! detection, and in-place inline group rename keyboard/IME input for `tray_groups_flyout`.
use super::{
    inside_rect, GroupAction, GroupHit, GroupModel, InlineEdit, LastGroupClick, ScrollAxis,
    PANEL_HEIGHT, PANEL_WIDTH, RAIL_APPLY_Y, RAIL_TOP_H, RAIL_WIDTH,
};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
};

const DOUBLE_CLICK_MS: u64 = 500;

impl GroupModel {
    pub fn apply_wheel(&mut self, delta: i32, p: POINT) {
        if self.scroll_drag.is_some() {
            return;
        }
        if p.x < self.px(RAIL_WIDTH) && self.rail_scrollbar().is_some() {
            self.rail_wheel += delta;
            self.rail_scroll -= self.rail_wheel / 120 * 62;
            self.rail_wheel %= 120;
            self.clamp_scrolls();
            return;
        }
        self.wheel += delta;
        self.scroll -= self.wheel / 120 * 75;
        self.wheel %= 120;
        self.clamp_scrolls();
    }

    pub fn hit(&self, p: POINT) -> Option<GroupHit> {
        if !inside_rect(self.rect(0, 0, PANEL_WIDTH, PANEL_HEIGHT), p) {
            return None;
        }
        if p.x < self.px(RAIL_WIDTH) {
            if p.y < self.px(RAIL_TOP_H) {
                if inside_rect(self.rect(6, 5, 81, 25), p) {
                    return Some(GroupHit::All);
                }
                if inside_rect(self.rect(92, 5, 44, 25), p) {
                    return Some(GroupHit::Cycle);
                }
                return None;
            }
            if p.y >= self.px(RAIL_APPLY_Y) {
                if inside_rect(self.apply_button_rect(), p) {
                    return Some(GroupHit::Apply);
                }
                if let Some(rc) = self.revert_button_rect() {
                    if inside_rect(rc, p) {
                        return Some(GroupHit::Revert);
                    }
                }
                return None;
            }
            if p.y >= self.px(self.rail_bottom()) {
                return inside_rect(self.undo_rect(), p).then_some(GroupHit::UndoDelete);
            }
            for (idx, row_rc) in self.rail_rows() {
                if !inside_rect(row_rc, p) {
                    continue;
                }
                let is_editing_row = self
                    .editing
                    .as_ref()
                    .is_some_and(|e| self.snapshot.groups[idx].id.custom_id() == Some(&e.group_id));
                if !is_editing_row {
                    if let Some(del_rc) = self.group_delete_button_for(idx, row_rc) {
                        if inside_rect(del_rc, p) {
                            return Some(GroupHit::DeleteGroup(idx));
                        }
                    }
                }
                return Some(GroupHit::Group(idx));
            }
            return None;
        }
        for (pin_idx, card_rc) in self.grid() {
            if !inside_rect(card_rc, p) {
                continue;
            }
            if let Some(btn) = self.card_remove_button(card_rc, pin_idx) {
                if inside_rect(btn, p) {
                    return Some(GroupHit::RemovePin(pin_idx));
                }
            }
            return Some(GroupHit::Card(pin_idx));
        }
        None
    }

    fn hit_scrollbar(&self, p: POINT) -> Option<(ScrollAxis, super::ScrollBar)> {
        if let Some(sb) = self
            .rail_scrollbar()
            .filter(|sb| inside_rect(sb.hit_track, p))
        {
            return Some((ScrollAxis::Rail, sb));
        }
        if let Some(sb) = self
            .grid_scrollbar()
            .filter(|sb| inside_rect(sb.hit_track, p))
        {
            return Some((ScrollAxis::Grid, sb));
        }
        None
    }

    pub fn clear_press_and_hover(&mut self, p: POINT) {
        self.pressed = None;
        if let Some((axis, _)) = self.hit_scrollbar(p) {
            self.scroll_hot = Some(axis);
            self.hot = None;
        } else {
            self.scroll_hot = None;
            self.hot = self.hit(p);
        }
    }

    pub fn commit_edit(&mut self) -> Option<GroupAction> {
        let edit = self.editing.take()?;
        let trimmed = edit.text.trim();
        if trimmed.is_empty() || trimmed == edit.original {
            return None;
        }
        Some(GroupAction::RenameGroup {
            id: edit.group_id,
            name: trimmed.to_owned(),
        })
    }

    pub fn input(&mut self, msg: u32, w: usize, p: POINT, ctrl: bool) -> Option<GroupAction> {
        self.input_at(msg, w, p, ctrl, Instant::now())
    }

    pub(super) fn input_at(
        &mut self,
        msg: u32,
        w: usize,
        p: POINT,
        ctrl: bool,
        now: Instant,
    ) -> Option<GroupAction> {
        if self.editing.is_some() {
            match msg {
                WM_KEYDOWN if w == 13 => return self.commit_edit(),
                WM_KEYDOWN if w == 27 => {
                    self.editing = None;
                    return None;
                }
                WM_KEYDOWN if ctrl && w == 65 => {
                    if let Some(edit) = &mut self.editing {
                        edit.select_all = true;
                        edit.high_surrogate = None;
                    }
                    return None;
                }
                WM_KEYDOWN if w == 8 => {
                    if let Some(edit) = &mut self.editing {
                        if edit.select_all {
                            edit.text.clear();
                            edit.select_all = false;
                        } else {
                            edit.text.pop();
                        }
                        edit.high_surrogate = None;
                    }
                    return None;
                }
                WM_CHAR => {
                    let u = w as u16;
                    if let Some(edit) = &mut self.editing {
                        if (0xd800..=0xdbff).contains(&u) {
                            edit.high_surrogate = Some(u);
                            return None;
                        }
                        let Some(Ok(c)) =
                            char::decode_utf16(edit.high_surrogate.take().into_iter().chain([u]))
                                .next()
                        else {
                            return None;
                        };
                        if !c.is_control() {
                            if edit.select_all {
                                edit.text.clear();
                                edit.select_all = false;
                            }
                            if edit.text.len() + c.len_utf8() <= 256
                                && edit.text.chars().count() < 64
                            {
                                edit.text.push(c);
                            }
                        }
                    }
                    return None;
                }
                WM_LBUTTONDOWN => {
                    let on_editing_row = self.editing.as_ref().is_some_and(|edit| {
                        self.rail_rows().any(|(idx, rc)| {
                            self.snapshot.groups[idx].id.custom_id() == Some(&edit.group_id)
                                && inside_rect(rc, p)
                        })
                    });
                    if on_editing_row {
                        if let Some(edit) = &mut self.editing {
                            edit.select_all = false;
                        }
                        return None;
                    }
                    self.pressed = None;
                    self.last_click = None;
                    return self.commit_edit();
                }
                _ => {}
            }
        }

        match msg {
            WM_MOUSEWHEEL => {
                self.apply_wheel((w >> 16) as i16 as i32, p);
                self.clear_press_and_hover(p);
            }
            WM_MOUSEMOVE => {
                if let Some((axis, start_y, start_scroll)) = self.scroll_drag {
                    if let Some(sb) = self.scrollbar_for(axis) {
                        if let Some(next) = crate::desktop::scrollbar_motion::offset(
                            start_y,
                            start_scroll,
                            p.y,
                            sb.max_scroll,
                            sb.travel_px,
                        ) {
                            match axis {
                                ScrollAxis::Rail => self.rail_scroll = next,
                                ScrollAxis::Grid => self.scroll = next,
                            }
                        }
                    } else {
                        self.scroll_drag = None;
                    }
                    self.scroll_hot = self.scroll_drag.map(|(a, _, _)| a);
                    self.hot = None;
                } else if let Some((axis, _)) = self.hit_scrollbar(p) {
                    self.scroll_hot = Some(axis);
                    self.hot = None;
                } else {
                    self.scroll_hot = None;
                    self.hot = self.hit(p);
                }
            }
            WM_LBUTTONDOWN => {
                if let Some((axis, sb)) = self.hit_scrollbar(p) {
                    self.pressed = None;
                    self.hot = None;
                    self.scroll_hot = Some(axis);
                    let cur = match axis {
                        ScrollAxis::Rail => self.rail_scroll,
                        ScrollAxis::Grid => self.scroll,
                    };
                    if p.y >= sb.thumb.top && p.y < sb.thumb.bottom {
                        self.scroll_drag = Some((axis, p.y, cur));
                    } else {
                        let page = match axis {
                            ScrollAxis::Rail => (self.rail_bottom() - RAIL_TOP_H - 30).max(90),
                            ScrollAxis::Grid => (PANEL_HEIGHT - 30).max(100),
                        };
                        let delta = if p.y < sb.thumb.top { -page } else { page };
                        match axis {
                            ScrollAxis::Rail => self.rail_scroll += delta,
                            ScrollAxis::Grid => self.scroll += delta,
                        }
                        self.clamp_scrolls();
                    }
                } else {
                    self.scroll_drag = None;
                    self.pressed = self.hit(p);
                }
            }
            WM_LBUTTONUP => {
                if self.scroll_drag.take().is_some() {
                    self.clear_press_and_hover(p);
                    return None;
                }
                let hit = self.pressed.take().filter(|h| Some(*h) == self.hit(p))?;
                return self.handle_click(hit, p, now);
            }
            _ => {}
        }
        None
    }

    fn handle_click(&mut self, hit: GroupHit, p: POINT, now: Instant) -> Option<GroupAction> {
        match hit {
            GroupHit::All => {
                self.last_click = None;
                self.undo_selection = None;
                self.preview_selected.clear();
                self.rebuild_visible_pins();
                self.scroll = 0;
                self.clamp_scrolls();
                None
            }
            GroupHit::Cycle => {
                self.last_click = None;
                Some(GroupAction::CycleDesktop)
            }
            GroupHit::Group(idx) => {
                let group = self.snapshot.groups.get(idx)?.clone();
                if let Some(custom_id) = group.id.custom_id().cloned() {
                    let dbl_tol = self.px(6);
                    let is_double = self.last_click.as_ref().is_some_and(|last| {
                        last.group_id == group.id
                            && now.saturating_duration_since(last.at)
                                <= Duration::from_millis(DOUBLE_CLICK_MS)
                            && (p.x - last.point.x).abs() <= dbl_tol
                            && (p.y - last.point.y).abs() <= dbl_tol
                    });
                    if is_double {
                        let prev = self.last_click.take().unwrap();
                        if prev.was_selected {
                            if !self.preview_selected.contains(&group.id) {
                                self.preview_selected.push(group.id.clone());
                            }
                        } else {
                            self.preview_selected.retain(|id| id != &group.id);
                        }
                        self.rebuild_visible_pins();
                        self.clamp_scrolls();
                        self.editing = Some(InlineEdit {
                            group_id: custom_id,
                            original: group.name.clone(),
                            text: group.name,
                            select_all: true,
                            high_surrogate: None,
                        });
                        return None;
                    }
                }
                let was_selected = self.is_preview_selected(&group.id);
                if was_selected {
                    self.preview_selected.retain(|id| id != &group.id);
                } else {
                    self.preview_selected.push(group.id.clone());
                }
                self.rebuild_visible_pins();
                self.scroll = 0;
                self.clamp_scrolls();
                self.last_click = (!group.id.is_ungrouped()).then_some(LastGroupClick {
                    group_id: group.id,
                    point: p,
                    at: now,
                    was_selected,
                });
                None
            }
            GroupHit::UndoDelete => {
                self.last_click = None;
                self.snapshot.deleted.as_ref()?;
                if let Some((index, id)) = self.undo_selection.take() {
                    self.preview_selected
                        .insert(index.min(self.preview_selected.len()), id);
                }
                Some(GroupAction::UndoDelete)
            }
            GroupHit::DeleteGroup(idx) => {
                self.last_click = None;
                let id = self.snapshot.groups.get(idx)?.id.custom_id()?.clone();
                self.undo_selection = self
                    .preview_selected
                    .iter()
                    .enumerate()
                    .find(|(_, group)| group.custom_id() == Some(&id))
                    .map(|(i, group)| (i, group.clone()));
                Some(GroupAction::DeleteGroup(id))
            }
            GroupHit::Apply => {
                self.last_click = None;
                self.is_dirty()
                    .then(|| GroupAction::ApplyVisibleGroups(self.preview_selected.clone()))
            }
            GroupHit::Revert => {
                self.last_click = None;
                self.undo_selection = None;
                self.preview_selected = self.snapshot.desktop_active.clone();
                self.rebuild_visible_pins();
                self.scroll = 0;
                self.clamp_scrolls();
                None
            }
            GroupHit::Card(pin_idx) => {
                self.last_click = None;
                self.snapshot
                    .pins
                    .get(pin_idx)
                    .map(|pin| GroupAction::FocusPin(pin.unit_id.clone()))
            }
            GroupHit::RemovePin(pin_idx) => {
                self.last_click = None;
                let pin = self.snapshot.pins.get(pin_idx)?;
                let group = pin.group_id.clone()?;
                Some(GroupAction::RemovePin {
                    unit: pin.unit_id.clone(),
                    group,
                })
            }
        }
    }
}
