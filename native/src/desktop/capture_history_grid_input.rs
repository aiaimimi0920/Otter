//! Virtual-grid pointer hit testing, Ctrl/Shift multi-select, and direct drag initiation.
use super::{drag, grid_nav, layout::Metrics, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Color(usize),
    Card(usize),
    CardDelete(usize),
    CardRecapture(usize),
    FooterPin,
    FooterCopy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Focus {
    #[default]
    Search,
    Color(usize),
    Card(usize),
}

#[derive(Clone, Copy)]
struct Press {
    point: POINT,
    hit: Hit,
}

#[derive(Default)]
pub(super) struct GridState {
    pub hover: Option<Hit>,
    pub scroll_hover: bool,
    pub scroll_drag: Option<(i32, i32)>,
    pub focus: Focus,
    pub selected: Vec<Arc<()>>,
    pub(super) anchor: Option<usize>,
    press: Option<Press>,
    tracking_leave: bool,
}

pub(super) unsafe fn hit_test(metrics: &Metrics, state: &State, pt: POINT) -> Option<Hit> {
    if pt.y >= metrics.footer_top && state.grid.borrow().selected.len() >= 2 {
        return [(false, Hit::FooterPin), (true, Hit::FooterCopy)]
            .into_iter()
            .find_map(|(copy, hit)| {
                PtInRect(&metrics.footer_button(copy), pt)
                    .as_bool()
                    .then_some(hit)
            });
    }
    if pt.y < metrics.header_bottom || pt.y >= metrics.footer_top {
        return None;
    }
    let scroll = state.scroll.get();
    let filter = state.filter.borrow();
    for rank in 0..filter.colors.len() {
        if PtInRect(&metrics.color_rect(rank, scroll), pt).as_bool() {
            return Some(Hit::Color(rank));
        }
    }
    let data = state.data.borrow();
    for row in metrics.visible_shot_rows(filter.shots.len(), scroll) {
        for col in 0..metrics.columns as usize {
            let rank = row * metrics.columns as usize + col;
            let Some(&slot) = filter.shots.get(rank) else {
                break;
            };
            let card = metrics.shot_rect(rank, scroll);
            if !PtInRect(&card, pt).as_bool() {
                continue;
            }
            if PtInRect(&metrics.delete_rect(card), pt).as_bool() {
                return Some(Hit::CardDelete(rank));
            }
            if data
                .screenshots
                .get(slot)
                .is_some_and(|s| s.region.is_some())
                && PtInRect(&metrics.recapture_rect(card), pt).as_bool()
            {
                return Some(Hit::CardRecapture(rank));
            }
            return Some(Hit::Card(rank));
        }
    }
    None
}

fn point(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

pub(super) unsafe fn on_mouse_move(hwnd: HWND, state: &State, lp: LPARAM) {
    let pt = point(lp);
    if !state.grid.borrow().tracking_leave {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        if TrackMouseEvent(&mut tme).is_ok() {
            state.grid.borrow_mut().tracking_leave = true;
        }
    }
    let Ok(metrics) = Metrics::compute(hwnd, state) else {
        return;
    };
    // ReleaseCapture synchronously reenters WM_CAPTURECHANGED. Retire press/scroll_drag first.
    let release = GetKeyState(VK_LBUTTON.0 as i32) >= 0 && {
        let mut g = state.grid.borrow_mut();
        g.press.take().is_some() || g.scroll_drag.take().is_some()
    };
    if release && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if let Some((start_y, start_scroll)) = state.grid.borrow().scroll_drag {
        if let Some((_, _, travel)) = metrics.scrollbar_metrics(state.scroll.get()) {
            if let Some(next) = crate::desktop::scrollbar_motion::offset(
                start_y,
                start_scroll,
                pt.y,
                metrics.max_scroll,
                travel,
            ) {
                if state.scroll.replace(next) != next {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
        }
        return;
    }
    let on_bar = metrics
        .scrollbar_metrics(state.scroll.get())
        .is_some_and(|(track, _, _)| PtInRect(&track, pt).as_bool());
    let hit = if on_bar {
        None
    } else {
        hit_test(&metrics, state, pt)
    };
    let mut start_drag_rank = None;
    let hover_changed = {
        let mut grid = state.grid.borrow_mut();
        if let Some(Press {
            point,
            hit: Hit::Card(rank),
        }) = grid.press
        {
            let cx = GetSystemMetrics(SM_CXDRAG).max(1) as u32;
            let cy = GetSystemMetrics(SM_CYDRAG).max(1) as u32;
            if point.x.abs_diff(pt.x) >= cx || point.y.abs_diff(pt.y) >= cy {
                grid.press = None;
                start_drag_rank = Some(rank);
            }
        }
        let changed = grid.hover != hit || grid.scroll_hover != on_bar;
        grid.hover = hit;
        grid.scroll_hover = on_bar;
        changed
    };
    if let Some(rank) = start_drag_rank {
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        if state.library.is_none() {
            drag::start_for_card(hwnd, state, rank);
        }
        return;
    }
    if hover_changed {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(super) unsafe fn on_mouse_leave(hwnd: HWND, state: &State) {
    let changed = {
        let mut grid = state.grid.borrow_mut();
        grid.tracking_leave = false;
        let bar = std::mem::replace(&mut grid.scroll_hover, false);
        grid.hover.take().is_some() || bar
    };
    if changed {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(super) fn clear_hover(state: &State) -> bool {
    state.grid.borrow_mut().hover.take().is_some()
}

pub(super) unsafe fn on_lbutton_down(hwnd: HWND, state: &State, lp: LPARAM) {
    let pt = point(lp);
    let Ok(metrics) = Metrics::compute(hwnd, state) else {
        return;
    };
    if PtInRect(&metrics.search_slot(), pt).as_bool() {
        if let Ok(edit) = GetDlgItem(Some(hwnd), search::ID as i32) {
            let _ = SetFocus(Some(edit));
        }
        return;
    }
    if pt.y >= metrics.header_bottom {
        let _ = SetFocus(Some(hwnd));
    }
    if let Some((_track, thumb, _)) = metrics
        .scrollbar_metrics(state.scroll.get())
        .filter(|(track, _, _)| PtInRect(track, pt).as_bool())
    {
        let mut g = state.grid.borrow_mut();
        g.press = None;
        g.hover = None;
        g.scroll_hover = true;
        if pt.y >= thumb.top && pt.y < thumb.bottom {
            g.scroll_drag = Some((pt.y, state.scroll.get()));
            drop(g);
            SetCapture(hwnd);
        } else {
            drop(g);
            let page = (metrics.footer_top - metrics.header_bottom).max(metrics.scale(68));
            let cur = state.scroll.get();
            let next = if pt.y < thumb.top {
                cur.saturating_sub(page)
            } else {
                cur.saturating_add(page)
            }
            .clamp(0, metrics.max_scroll);
            state.scroll.set(next);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        return;
    }
    if let Some(hit) = hit_test(&metrics, state, pt) {
        state.grid.borrow_mut().press = Some(Press { point: pt, hit });
        SetCapture(hwnd);
    }
}

pub(super) unsafe fn on_lbutton_up(hwnd: HWND, state: &State, lp: LPARAM) {
    let (was_scroll_drag, press) = {
        let mut g = state.grid.borrow_mut();
        (g.scroll_drag.take().is_some(), g.press.take())
    };
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    let Ok(metrics) = Metrics::compute(hwnd, state) else {
        return;
    };
    let pt = point(lp);
    if was_scroll_drag {
        let on_bar = metrics
            .scrollbar_metrics(state.scroll.get())
            .is_some_and(|(track, _, _)| PtInRect(&track, pt).as_bool());
        state.grid.borrow_mut().scroll_hover = on_bar;
        let _ = InvalidateRect(Some(hwnd), None, false);
        return;
    }
    let Some(press) = press else {
        return;
    };
    if hit_test(&metrics, state, pt) != Some(press.hit) {
        return;
    }
    activate_hit(hwnd, state, press.hit);
}

pub(super) unsafe fn cancel_pointer(hwnd: HWND, state: &State) {
    let (had_press, had_drag, had_hover) = {
        let mut g = state.grid.borrow_mut();
        let had_press = g.press.take().is_some();
        let had_drag = g.scroll_drag.take().is_some();
        let had_hover = had_drag && std::mem::replace(&mut g.scroll_hover, false);
        (had_press, had_drag, had_hover)
    };
    if (had_press || had_drag) && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if had_drag || had_hover {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

unsafe fn activate_hit(hwnd: HWND, state: &State, hit: Hit) {
    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
    let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
    let action = match hit {
        Hit::Color(rank) => {
            state.grid.borrow_mut().focus = Focus::Color(rank);
            grid_nav::color_action(state, rank)
        }
        Hit::CardDelete(rank) => grid_nav::delete_action(state, rank),
        Hit::CardRecapture(rank) => grid_nav::recapture_action(state, rank),
        Hit::FooterPin => grid_nav::batch_reuse_action(state),
        Hit::FooterCopy if state.library.is_some() => state
            .library
            .as_ref()
            .and_then(|lib| lib.action(&state.grid.borrow().selected, true)),
        Hit::FooterCopy => {
            if grid_nav::batch_ready(state, &state.grid.borrow().selected) {
                drag::copy_selection(hwnd, state);
            }
            return;
        }
        Hit::Card(rank) if ctrl || shift => {
            grid_nav::update_selection(state, rank, ctrl, shift);
            let _ = layout::clamp_and_invalidate(hwnd, state);
            return;
        }
        Hit::Card(rank) => {
            {
                let mut g = state.grid.borrow_mut();
                g.selected.clear();
                g.anchor = Some(rank);
                g.focus = Focus::Card(rank);
            }
            let _ = layout::clamp_and_invalidate(hwnd, state);
            grid_nav::reuse_action(state, rank)
        }
    };
    if let Some(action) = action {
        state.view.borrow_mut().action = Some((state.origin.clone(), action));
    }
}
