//! Repeated `R` / `Shift+R` historical-region cycling, `[⌖]` recapture prefill, and arrow-key fine adjustment.
use super::*;
use crate::capture_last_region::{Last, RecentRegions};
use crate::capture_loupe_layout::Bounds;

pub(super) struct CycleState {
    regions: RecentRegions,
    prefill: Option<Last>,
    active_step: Option<usize>,
    badge: Option<(usize, usize)>,
}

impl CycleState {
    pub(super) fn new(regions: RecentRegions, prefill: Option<Last>) -> Self {
        Self {
            regions,
            prefill,
            active_step: None,
            badge: None,
        }
    }

    pub(super) fn has_prefill(&self) -> bool {
        self.prefill.is_some()
    }

    pub(super) fn clear_badge(&mut self) {
        self.badge = None;
    }

    pub(super) fn badge_text(&self) -> Option<String> {
        let (index, total) = self.badge?;
        Some(crate::ui_text::format2(
            "capture-region-cycle-tag",
            "index",
            index,
            "total",
            total,
        ))
    }
}

fn local_rect(origin: POINT, [l, t, r, b]: [i32; 4]) -> Option<RECT> {
    Some(RECT {
        left: l.checked_sub(origin.x)?,
        top: t.checked_sub(origin.y)?,
        right: r.checked_sub(origin.x)?,
        bottom: b.checked_sub(origin.y)?,
    })
}

fn install_rect(state: &Selection, rect: Bounds) -> bool {
    let Some(rect) = local_rect(state.origin, rect) else {
        return false;
    };
    let mut model = state.model.get();
    model.rect = Some(rect);
    state.model.set(model);
    state.adjusting.set(true);
    true
}

pub(super) fn apply_prefill(state: &Selection, displays: &[Bounds]) -> bool {
    let prefill = state.cycle.borrow_mut().prefill.take();
    prefill.is_none_or(|last| {
        last.restore(displays)
            .is_some_and(|rect| install_rect(state, rect))
    })
}

pub(super) unsafe fn handle_key(state: &Selection, wp: WPARAM) -> bool {
    let mut model = state.model.get();
    if model.is_dragging() {
        return false;
    }
    if wp.0 == b'R' as usize
        && GetKeyState(VK_CONTROL.0 as i32) >= 0
        && GetKeyState(VK_MENU.0 as i32) >= 0
    {
        let Some(hud) = state.hud.get() else {
            return false;
        };
        let displays = hud.displays();
        let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
        let restored = {
            let mut cycle = state.cycle.borrow_mut();
            let total = cycle.regions.valid_count(displays);
            if total == 0 {
                None
            } else {
                let next = match cycle.active_step {
                    None if shift => total - 1,
                    None => 0,
                    Some(cur) if shift => (cur + total - 1) % total,
                    Some(cur) => (cur + 1) % total,
                };
                cycle
                    .regions
                    .cycle(next, displays)
                    .map(|(rect, index, count)| {
                        cycle.active_step = Some(index - 1);
                        cycle.badge = Some((index, count));
                        rect
                    })
            }
        };
        if restored.is_some_and(|rect| install_rect(state, rect)) {
            state.redraw();
        }
        return true;
    }
    if !state.adjusting.get()
        || GetKeyState(VK_CONTROL.0 as i32) < 0
        || GetKeyState(VK_MENU.0 as i32) < 0
    {
        return false;
    }
    let step = if GetKeyState(VK_SHIFT.0 as i32) < 0 {
        10
    } else {
        1
    };
    let before = model.rect;
    match wp.0 as u16 {
        0x25 => model.nudge(-step, 0),
        0x26 => model.nudge(0, -step),
        0x27 => model.nudge(step, 0),
        0x28 => model.nudge(0, step),
        0x0d => {
            let Some(hud) = state.hud.get() else {
                return false;
            };
            if model
                .rect
                .and_then(|r| super::super::capture_crop::screen_rectangle(state.origin, r).ok())
                .is_some_and(|r| {
                    crate::capture_last_region::covered(
                        [r.left, r.top, r.right, r.bottom],
                        hud.displays(),
                    )
                })
            {
                state.accepted.set(true);
                state.done.set(true);
            }
            return true;
        }
        _ => return false,
    }
    state.model.set(model);
    if before != model.rect {
        state.redraw_change(before, model.rect);
    }
    true
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_region_cycle_tests.rs"]
mod tests;
