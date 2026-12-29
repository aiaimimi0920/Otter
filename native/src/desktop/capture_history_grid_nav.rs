//! CaptureHistory keyboard navigation, multi-select updates, and action builders.
use super::{grid::Focus, layout::Metrics, *};

pub(super) fn reconcile(state: &State) {
    let data = state.data.borrow();
    let filter = state.filter.borrow();
    let mut grid = state.grid.borrow_mut();
    if state.library.is_some() {
        // Never apply a destructive batch to hidden matches or a new source.
        grid.selected.clear();
    } else {
        grid.selected.retain(|key| data.by_key(key).is_some());
    }
    grid.focus = match grid.focus {
        Focus::Color(i) if !filter.colors.is_empty() => {
            Focus::Color(i.min(filter.colors.len() - 1))
        }
        Focus::Card(i) if !filter.shots.is_empty() => Focus::Card(i.min(filter.shots.len() - 1)),
        _ => Focus::Search,
    };
    // A rank in a refreshed filter may now refer to a different shot.
    grid.anchor = None;
    grid.hover = None;
}

pub(super) fn update_selection(state: &State, rank: usize, ctrl: bool, shift: bool) {
    let filter = state.filter.borrow();
    let shots = &filter.shots;
    let mut grid = state.grid.borrow_mut();
    grid.focus = Focus::Card(rank);
    if shift {
        let start = grid.anchor.unwrap_or(rank).min(rank);
        let end = grid.anchor.unwrap_or(rank).max(rank);
        grid.selected.clear();
        for i in start..=end {
            if let Some(key) = shots.get(i).and_then(|&slot| state.key(slot)) {
                grid.selected.push(key);
            }
        }
    } else if ctrl {
        if let Some(key) = shots.get(rank).and_then(|&slot| state.key(slot)) {
            if let Some(pos) = grid.selected.iter().position(|k| Arc::ptr_eq(k, &key)) {
                grid.selected.remove(pos);
            } else {
                grid.selected.push(key);
            }
            grid.anchor = Some(rank);
        }
    }
}

pub(super) unsafe fn key_down(hwnd: HWND, state: &State, wp: WPARAM) -> bool {
    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
    let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
    let key = wp.0 as u16;
    if ctrl && key == b'H' as u16 && state.library.is_some() {
        state.view.borrow_mut().open = Some((state.origin.clone(), Page::History));
        return true;
    }
    if key == VK_ESCAPE.0 || (ctrl && key == b'H' as u16) {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        return true;
    }
    let (colors, shots) = {
        let f = state.filter.borrow();
        (f.colors.len(), f.shots.len())
    };
    if key == VK_TAB.0 {
        let current = state.grid.borrow().focus;
        set_focus(hwnd, state, next_tab_focus(current, shift, colors, shots));
        return true;
    }
    if ctrl && key == b'A' as u16 {
        state.grid.borrow_mut().selected = state
            .filter
            .borrow()
            .shots
            .iter()
            .filter_map(|&slot| state.key(slot))
            .collect();
        let _ = layout::clamp_and_invalidate(hwnd, state);
        return true;
    }
    let cur = state.grid.borrow().focus;
    if key == VK_DELETE.0 {
        if let Some(lib) = &state.library {
            let grid = state.grid.borrow();
            if !grid.selected.is_empty() {
                if let Some(action) = lib.action(&grid.selected, true) {
                    state.view.borrow_mut().action = Some((state.origin.clone(), action));
                }
                return true;
            }
        }
        if let Focus::Card(rank) = cur {
            if let Some(action) = delete_action(state, rank) {
                state.view.borrow_mut().action = Some((state.origin.clone(), action));
            }
            return true;
        }
    }
    if matches!(key, 0x0D | 0x20) {
        let action = match cur {
            Focus::Color(rank) => color_action(state, rank),
            Focus::Card(rank) if key == 0x20 && ctrl => {
                update_selection(state, rank, true, false);
                let _ = layout::clamp_and_invalidate(hwnd, state);
                return true;
            }
            Focus::Card(rank) => card_activation(state, rank, ctrl),
            Focus::Search => None,
        };
        if let Some(action) = action {
            state.view.borrow_mut().action = Some((state.origin.clone(), action));
        }
        return true;
    }
    if let Some(next) = arrow_focus(cur, key, colors, shots) {
        set_focus(hwnd, state, next);
        return true;
    }
    false
}

pub(super) fn card_activation(state: &State, rank: usize, batch: bool) -> Option<Action> {
    if batch {
        batch_reuse_action(state)
    } else {
        reuse_action(state, rank)
    }
}

fn next_tab_focus(cur: Focus, back: bool, colors: usize, shots: usize) -> Focus {
    let mut stops = vec![Focus::Search];
    if colors > 0 {
        stops.push(Focus::Color(0));
    }
    if shots > 0 {
        stops.push(Focus::Card(0));
    }
    let idx = stops
        .iter()
        .position(|s| std::mem::discriminant(s) == std::mem::discriminant(&cur))
        .unwrap_or(0);
    let len = stops.len();
    stops[if back {
        (idx + len - 1) % len
    } else {
        (idx + 1) % len
    }]
}

fn arrow_focus(cur: Focus, key: u16, colors: usize, shots: usize) -> Option<Focus> {
    match (cur, key) {
        (Focus::Color(i), 0x25) => Some(Focus::Color(i.saturating_sub(1))),
        (Focus::Color(i), 0x27) if colors > 0 => Some(Focus::Color((i + 1).min(colors - 1))),
        (Focus::Color(_), 0x28) if shots > 0 => Some(Focus::Card(0)),
        (Focus::Card(i), 0x25) => Some(Focus::Card(i.saturating_sub(1))),
        (Focus::Card(i), 0x27) if shots > 0 => Some(Focus::Card((i + 1).min(shots - 1))),
        (Focus::Card(i), 0x26) => Some(if i >= 3 {
            Focus::Card(i - 3)
        } else if colors > 0 {
            Focus::Color(0)
        } else {
            Focus::Card(i)
        }),
        (Focus::Card(i), 0x28) if shots > 0 => Some(Focus::Card((i + 3).min(shots - 1))),
        _ => None,
    }
}

unsafe fn set_focus(hwnd: HWND, state: &State, next: Focus) {
    state.grid.borrow_mut().focus = next;
    if next == Focus::Search {
        if let Ok(edit) = GetDlgItem(Some(hwnd), search::ID as i32) {
            let _ = SetFocus(Some(edit));
        }
    } else {
        let _ = SetFocus(Some(hwnd));
        if let Ok(metrics) = Metrics::compute(hwnd, state) {
            let scroll = state.scroll.get();
            let rect = match next {
                Focus::Color(rank) => metrics.color_rect(rank, scroll),
                Focus::Card(rank) => metrics.shot_rect(rank, scroll),
                Focus::Search => unreachable!(),
            };
            if let Some(next_scroll) = metrics.reveal_scroll(rect, scroll) {
                state.scroll.set(next_scroll);
            }
        }
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
}

pub(super) fn color_action(state: &State, rank: usize) -> Option<Action> {
    let slot = *state.filter.borrow().colors.get(rank)?;
    let data = state.data.borrow();
    let entry = data.colors.get(slot)?;
    Some(Action::Color(
        crate::stroke_style::Color(entry.rgb.r, entry.rgb.g, entry.rgb.b),
        entry.hex.clone(),
    ))
}

pub(super) fn reuse_action(state: &State, rank: usize) -> Option<Action> {
    let slot = *state.filter.borrow().shots.get(rank)?;
    if let Some(lib) = &state.library {
        return lib.action(&[state.key(slot)?], false);
    }
    let data = state.data.borrow();
    let entry = data.screenshots.get(slot)?;
    let image = state.view.borrow().previews.get(entry)?.image.clone();
    Some(Action::Reuse(entry.key.clone(), image))
}

pub(super) fn batch_reuse_action(state: &State) -> Option<Action> {
    let grid = state.grid.borrow();
    let keys = &grid.selected;
    if keys.len() < 2 {
        return None;
    }
    if let Some(lib) = &state.library {
        return lib.action(keys, false);
    }
    let mut items = Vec::new();
    let ready = visit_batch(state, keys, |key, preview| {
        items.push((key.clone(), preview.image.clone()));
    });
    Some(if ready {
        Action::ReuseBatch(items)
    } else {
        Action::ReuseBatchUnavailable
    })
}

pub(super) fn batch_ready(state: &State, keys: &[Arc<()>]) -> bool {
    if let Some(lib) = &state.library {
        return keys.len() >= 2 && lib.ready(keys);
    }
    visit_batch(state, keys, |_, _| {})
}

// Use the same all-or-nothing eligibility for the footer and activation. Painting must
// not build an action, clone images or touch the clipboard just to style the buttons.
fn visit_batch(
    state: &State,
    keys: &[Arc<()>],
    mut visit: impl FnMut(&Arc<()>, &crate::capture_history::image::Preview),
) -> bool {
    if !(2..=crate::desktop::open_job::MAX_BATCH).contains(&keys.len()) {
        return false;
    }
    let data = state.data.borrow();
    let view = state.view.borrow();
    for key in keys {
        let Some(preview) = data.by_key(key).and_then(|shot| view.previews.get(shot)) else {
            return false;
        };
        visit(key, preview);
    }
    true
}

pub(super) fn delete_action(state: &State, rank: usize) -> Option<Action> {
    let slot = *state.filter.borrow().shots.get(rank)?;
    if let Some(lib) = &state.library {
        return lib.action(&[state.key(slot)?], true);
    }
    let data = state.data.borrow();
    Some(Action::Delete(data.screenshots.get(slot)?.key.clone()))
}

pub(super) fn recapture_action(state: &State, rank: usize) -> Option<Action> {
    let slot = *state.filter.borrow().shots.get(rank)?;
    let data = state.data.borrow();
    Some(Action::Recapture(
        data.screenshots.get(slot)?.last_region()?,
    ))
}
