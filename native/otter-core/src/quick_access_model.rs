//! Pure state machine, shared idle countdown, same-spot ear layout, wheel scrolling,
//! and toast collision avoidance for Quick Access (Scheme A multi-card stack).
use crate::wave3_prefs::{QuickAccessPrefs, DEFAULT_MAX_COUNT, MAX_MAX_COUNT, MIN_MAX_COUNT};

pub const CARD_W_DIP: i32 = 252;
pub const CARD_H_DIP: i32 = 154;
pub const CARD_GAP_DIP: i32 = 10;
pub const EAR_COLLAPSED_W_DIP: i32 = 14;
pub const EAR_EXPANDED_W_DIP: i32 = 18;
pub const EAR_H_DIP: i32 = 48;
pub const EAR_CARD_GAP_DIP: i32 = 8;
pub const MARGIN_TOP_DIP: i32 = 16;
pub const MARGIN_BOTTOM_DIP: i32 = 16;
pub const MAX_VISIBLE_SLOTS: usize = 4;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl WorkArea {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn intersects(self, other: Self) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemMeta {
    pub id: u64,
    pub locked: bool,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CardSlot {
    pub id: u64,
    pub rect: WorkArea,
    pub locked: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DockLayout {
    pub ear_rect: WorkArea,
    pub cards: Vec<CardSlot>,
    pub visible_slots: usize,
    pub overflow_above: usize,
    pub overflow_below: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TickOutcome {
    Idle,
    Tick(f32),
    Folded,
}

pub fn scale_dip(dip: i32, dpi: u32) -> i32 {
    let clamped = dpi.clamp(96, 768) as i32;
    (dip * clamped + 48) / 96
}

#[derive(Clone, Debug)]
pub struct DockModel {
    corner: crate::wave3_prefs::DockCorner,
    items: Vec<ItemMeta>,
    max_count: usize,
    timeout_ms: Option<u64>,
    expanded: bool,
    scroll_offset: usize,
    suspend_depth: u32,
    hovered_card: bool,
    hovered_ear: bool,
    dragging: bool,
    ocr_busy: bool,
    idle_started_ms: Option<u64>,
    frozen_elapsed_ms: Option<u64>,
}

impl Default for DockModel {
    fn default() -> Self {
        Self::new(QuickAccessPrefs::default())
    }
}

impl DockModel {
    pub fn new(prefs: QuickAccessPrefs) -> Self {
        Self {
            items: Vec::new(),
            corner: prefs.corner,
            max_count: prefs.max_count.clamp(MIN_MAX_COUNT, MAX_MAX_COUNT) as usize,
            timeout_ms: prefs.auto_fold.duration_ms(),
            expanded: false,
            scroll_offset: 0,
            suspend_depth: 0,
            hovered_card: false,
            hovered_ear: false,
            dragging: false,
            ocr_busy: false,
            idle_started_ms: None,
            frozen_elapsed_ms: None,
        }
    }

    pub fn max_count(&self) -> usize {
        self.max_count
    }

    pub fn timeout_ms(&self) -> Option<u64> {
        self.timeout_ms
    }

    pub fn is_suspended(&self) -> bool {
        self.suspend_depth > 0
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn items(&self) -> &[ItemMeta] {
        &self.items
    }

    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    pub fn corner(&self) -> crate::wave3_prefs::DockCorner {
        self.corner
    }

    // Folding changes only the viewport, never the FIFO or the identities of its items.
    fn stack_items(&self) -> impl Iterator<Item = &ItemMeta> {
        self.items
            .iter()
            .filter(|item| self.expanded || item.locked)
    }

    pub fn selected_ids(&self) -> Vec<u64> {
        self.items
            .iter()
            .filter(|item| item.selected)
            .map(|item| item.id)
            .collect()
    }

    pub fn countdown_paused(&self) -> bool {
        self.timeout_ms.is_none()
            || self.is_suspended()
            || self.hovered_card
            || self.hovered_ear
            || self.dragging
            || self.ocr_busy
            || self.items.iter().all(|item| item.locked)
    }

    pub fn reset_and_sync_timer(&mut self, now_ms: u64) {
        if !self.expanded || self.items.is_empty() {
            self.idle_started_ms = None;
            self.frozen_elapsed_ms = None;
        } else if self.countdown_paused() {
            self.idle_started_ms = None;
            self.frozen_elapsed_ms = None;
        } else {
            self.idle_started_ms = Some(now_ms);
            self.frozen_elapsed_ms = None;
        }
    }

    /// Push newest item at index 0; returns oldest evicted IDs (FIFO order).
    pub fn push(&mut self, id: u64, now_ms: u64) -> Vec<u64> {
        self.items.insert(
            0,
            ItemMeta {
                id,
                locked: false,
                selected: false,
            },
        );
        self.scroll_offset = 0;
        // Suspension hides the dock, not the new item's post-resume viewport.
        self.expanded = true;
        let evicted = self.trim_excess();
        self.reset_and_sync_timer(now_ms);
        evicted
    }

    pub fn apply_prefs(&mut self, prefs: QuickAccessPrefs, now_ms: u64) -> Vec<u64> {
        self.corner = prefs.corner;
        self.max_count = prefs
            .max_count
            .clamp(MIN_MAX_COUNT, MAX_MAX_COUNT)
            .max(DEFAULT_MAX_COUNT.min(MIN_MAX_COUNT)) as usize;
        self.timeout_ms = prefs.auto_fold.duration_ms();
        let evicted = self.trim_excess();
        // A short work area can show fewer than four cards. Only the view knows
        // its actual capacity; preserve the current page when changing sides.
        self.clamp_scroll(1);
        if self.items.is_empty() {
            self.expanded = false;
        }
        self.reset_and_sync_timer(now_ms);
        evicted
    }

    fn trim_excess(&mut self) -> Vec<u64> {
        let mut evicted = Vec::new();
        while self.items.len() > self.max_count {
            if let Some(old) = self.items.pop() {
                evicted.push(old.id);
            }
        }
        evicted
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(pos) = self.items.iter().position(|item| item.id == id) else {
            return false;
        };
        self.items.remove(pos);
        if self.items.is_empty() {
            self.expanded = false;
            self.scroll_offset = 0;
            self.idle_started_ms = None;
            self.frozen_elapsed_ms = None;
        } else {
            self.clamp_scroll(1);
        }
        true
    }

    pub fn toggle_ear(&mut self, now_ms: u64) -> bool {
        if self.items.is_empty() {
            self.expanded = false;
            self.idle_started_ms = None;
            return false;
        }
        self.expanded = !self.expanded;
        self.scroll_offset = 0;
        if self.expanded {
            self.reset_and_sync_timer(now_ms);
        } else {
            self.idle_started_ms = None;
            self.frozen_elapsed_ms = None;
        }
        true
    }

    pub fn set_hover_card(&mut self, hovered: bool, now_ms: u64) {
        if self.hovered_card != hovered {
            self.hovered_card = hovered;
            self.sync_pause_flag(hovered, now_ms);
        }
    }

    pub fn set_hover_ear(&mut self, hovered: bool, now_ms: u64) {
        if self.hovered_ear != hovered {
            self.hovered_ear = hovered;
            self.sync_pause_flag(hovered, now_ms);
        }
    }

    pub fn set_dragging(&mut self, dragging: bool, now_ms: u64) {
        if self.dragging != dragging {
            self.dragging = dragging;
            self.sync_pause_flag(dragging, now_ms);
        }
    }

    pub fn set_ocr_busy(&mut self, busy: bool, now_ms: u64) {
        if self.ocr_busy != busy {
            self.ocr_busy = busy;
            self.sync_pause_flag(busy, now_ms);
        }
    }

    fn sync_pause_flag(&mut self, entering: bool, now_ms: u64) {
        if entering {
            self.idle_started_ms = None;
            self.frozen_elapsed_ms = None;
        } else if self.expanded && !self.items.is_empty() && !self.countdown_paused() {
            self.idle_started_ms = Some(now_ms);
            self.frozen_elapsed_ms = None;
        }
    }

    pub fn toggle_lock(&mut self, id: u64, now_ms: u64) -> Option<bool> {
        let item = self.items.iter_mut().find(|item| item.id == id)?;
        item.locked = !item.locked;
        let locked = item.locked;
        if !self.expanded {
            self.clamp_scroll(1);
        }
        self.reset_and_sync_timer(now_ms);
        Some(locked)
    }

    pub fn toggle_select(&mut self, id: u64) -> Option<bool> {
        let item = self.items.iter_mut().find(|item| item.id == id)?;
        item.selected = !item.selected;
        Some(item.selected)
    }

    pub fn clear_selection(&mut self) {
        for item in &mut self.items {
            item.selected = false;
        }
    }

    pub fn suspend(&mut self, now_ms: u64) {
        let prev = self.suspend_depth;
        self.suspend_depth = self.suspend_depth.saturating_add(1);
        if prev == 0 && self.expanded {
            if let Some(start) = self.idle_started_ms.take() {
                self.frozen_elapsed_ms = Some(now_ms.saturating_sub(start));
            }
        }
    }

    pub fn resume(&mut self, now_ms: u64) {
        if self.suspend_depth == 0 {
            return;
        }
        self.suspend_depth -= 1;
        if self.suspend_depth == 0 {
            let frozen = self.frozen_elapsed_ms.take().unwrap_or(0);
            if self.expanded && !self.items.is_empty() && !self.countdown_paused() {
                self.idle_started_ms = Some(now_ms.saturating_sub(frozen));
            }
        }
    }

    pub fn remaining_fraction(&self, now_ms: u64) -> f32 {
        if !self.expanded || self.items.is_empty() || self.countdown_paused() {
            return 1.0;
        }
        let Some(timeout) = self.timeout_ms else {
            return 1.0;
        };
        let Some(start) = self.idle_started_ms else {
            return 1.0;
        };
        let elapsed = now_ms.saturating_sub(start);
        (1.0 - elapsed as f32 / timeout as f32).clamp(0.0, 1.0)
    }

    pub fn tick(&mut self, now_ms: u64) -> TickOutcome {
        if !self.expanded || self.items.is_empty() {
            return TickOutcome::Idle;
        }
        if self.countdown_paused() {
            return TickOutcome::Tick(1.0);
        }
        let Some(timeout) = self.timeout_ms else {
            return TickOutcome::Tick(1.0);
        };
        let start = *self.idle_started_ms.get_or_insert(now_ms);
        let elapsed = now_ms.saturating_sub(start);
        if elapsed >= timeout {
            self.expanded = false;
            self.scroll_offset = 0;
            self.idle_started_ms = None;
            self.frozen_elapsed_ms = None;
            TickOutcome::Folded
        } else {
            TickOutcome::Tick((1.0 - elapsed as f32 / timeout as f32).clamp(0.0, 1.0))
        }
    }

    pub fn visible_slots_for(&self, work: WorkArea, dpi: u32) -> usize {
        let card_h = scale_dip(CARD_H_DIP, dpi);
        let gap = scale_dip(CARD_GAP_DIP, dpi);
        let margin_t = scale_dip(MARGIN_TOP_DIP, dpi);
        let margin_b = scale_dip(MARGIN_BOTTOM_DIP, dpi);
        let usable = (work.height() - margin_t - margin_b + gap).max(card_h);
        (usable / (card_h + gap)).clamp(1, MAX_VISIBLE_SLOTS as i32) as usize
    }

    pub fn scroll_by(&mut self, delta_steps: i32, visible_slots: usize) -> bool {
        let delta_steps = if self.corner.top() {
            delta_steps.saturating_neg()
        } else {
            delta_steps
        };
        let slots = visible_slots.max(1);
        let max_offset = self.stack_items().count().saturating_sub(slots);
        let prev = self.scroll_offset.min(max_offset);
        let next = if delta_steps > 0 {
            prev.saturating_add(delta_steps as usize).min(max_offset)
        } else {
            prev.saturating_sub(delta_steps.unsigned_abs() as usize)
        };
        self.scroll_offset = next;
        next != prev
    }

    fn clamp_scroll(&mut self, visible_slots: usize) {
        let max_offset = self
            .stack_items()
            .count()
            .saturating_sub(visible_slots.max(1));
        if self.scroll_offset > max_offset {
            self.scroll_offset = max_offset;
        }
    }
}
#[path = "quick_access_layout.rs"]
mod layout;

#[cfg(test)]
#[path = "quick_access_model_tests.rs"]
mod tests;
