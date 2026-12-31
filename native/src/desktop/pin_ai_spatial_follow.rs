//! Canvas selection observation, orb follow/placement, in-place A/B review presentation,
//! and host window move tracking for O2 Spatial AI.
use super::{
    ab_overlay::AbOverlayWindow,
    model::AiTarget,
    orb::OrbWindow,
    panel_window::BottomAiPanel,
    target::{current_subcontrol_target, eligible_pin, screen_orb_origin},
};
use crate::desktop::State;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetWindowRect, IsWindowVisible, HTCAPTION, WM_NCLBUTTONDOWN,
};

pub(in crate::desktop) fn note_created_element(state: &State, index: usize, revision: u64) {
    if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
        s.recent_element = Some((index, revision));
    }
}

pub(in crate::desktop) fn clear_recent_element(state: &State) {
    if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
        s.recent_element = None;
    }
}

pub(in crate::desktop) unsafe fn hide_yellow_highlight(state: &State) {
    let hl = if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
        s.hovered_ref_idx = None;
        s.hover_dirty = false;
        s.highlight.clone()
    } else {
        None
    };
    if let Some(h) = hl {
        h.hide();
    }
}

pub(in crate::desktop) unsafe fn hide_orb_instant(state: &State) {
    let orb = state
        .pin_ai_spatial
        .try_borrow_mut()
        .ok()
        .and_then(|mut s| {
            s.pending_hint = None;
            s.orb.clone()
        });
    if let Some(orb) = orb {
        orb.hide_instant();
    }
}

pub(in crate::desktop) unsafe fn dispatch_frame_button(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if !crate::desktop::procedure::focus_host(hwnd, state) {
        return LRESULT(0);
    }
    hide_orb_instant(state);
    let mut before = RECT::default();
    let caption = msg == WM_NCLBUTTONDOWN
        && wp.0 == HTCAPTION as usize
        && GetWindowRect(hwnd, &mut before).is_ok();
    if msg == WM_NCLBUTTONDOWN {
        let _ = crate::desktop::priority_input::refresh(hwnd, state, true);
    }
    let out = DefWindowProcW(hwnd, msg, wp, lp);
    if caption && state.lifetime.owns(hwnd) {
        let mut after = RECT::default();
        if GetWindowRect(hwnd, &mut after).is_ok()
            && (after.left - before.left).abs() <= 3
            && (after.top - before.top).abs() <= 3
        {
            clear_recent_element(state);
            observe_canvas_selection(hwnd, state, true);
        }
    }
    out
}

pub(in crate::desktop) unsafe fn observe_canvas_selection(
    owner: HWND,
    state: &State,
    allow_whole_pin: bool,
) {
    if !eligible_pin(state) {
        hide_orb_instant(state);
        return;
    }
    let recent = state
        .pin_ai_spatial
        .try_borrow()
        .ok()
        .and_then(|s| s.recent_element);
    let next_target = {
        let Ok(c) = state.canvas.try_borrow() else {
            return;
        };
        if c.editor.draft().is_some() || c.marquee.is_some() {
            None
        } else if let Some((sub, _)) = current_subcontrol_target(&c, recent) {
            Some(sub)
        } else if allow_whole_pin {
            Some(AiTarget::WholePin)
        } else {
            None
        }
    };

    let Some(target) = next_target else {
        let orb = if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
            s.pending_hint = None;
            s.active_target = None;
            s.orb.clone()
        } else {
            None
        };
        if let Some(orb) = orb {
            orb.hide_instant();
        }
        return;
    };

    let (auto_hint, in_review, hide_comp, hide_orb) = {
        let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() else {
            return;
        };
        let changed = s
            .active_target
            .as_ref()
            .is_none_or(|prev| prev.key() != target.key());
        s.active_target = Some(target.clone());
        s.pending_hint = None;
        (
            s.auto_hint,
            !s.extra_expand && s.review.is_some(),
            changed.then(|| s.composer.clone()).flatten(),
            changed.then(|| s.orb.clone()).flatten(),
        )
    };
    if let Some(c) = hide_comp {
        hide_yellow_highlight(state);
        c.hide();
    }
    if let Some(o) = hide_orb {
        o.hide_instant();
    }

    if !auto_hint || in_review {
        hide_orb_instant(state);
        return;
    }
    match super::gate::available(state) {
        Some(true) => show_orb(owner, state, &target),
        Some(false) => hide_orb_instant(state),
        None => {
            hide_orb_instant(state);
            state.pin_ai_spatial.borrow_mut().pending_hint = Some(std::time::Instant::now());
        }
    }
}

pub(in crate::desktop) unsafe fn settle_hint(owner: HWND, state: &State, ready: Option<bool>) {
    let target = {
        let mut s = state.pin_ai_spatial.borrow_mut();
        if ready != Some(true) && s.orb.as_ref().is_some_and(|o| o.is_visible()) {
            let orb = s.orb.clone();
            drop(s);
            if let Some(orb) = orb {
                orb.hide_instant();
            }
            return;
        }
        let Some(at) = s.pending_hint else { return };
        if !s.auto_hint
            || ready == Some(false)
            || at.elapsed() > std::time::Duration::from_secs(2)
            || (!s.extra_expand && s.review.is_some())
            || s.composer.as_ref().is_some_and(|c| c.is_visible())
        {
            s.pending_hint = None;
            return;
        }
        if ready.is_none() {
            return;
        }
        s.pending_hint = None;
        s.active_target.clone()
    };
    if let Some(target) = target.filter(|_| IsWindowVisible(owner).as_bool() && eligible_pin(state))
    {
        show_orb(owner, state, &target);
    }
}

unsafe fn show_orb(owner: HWND, state: &State, target: &AiTarget) {
    let existing_orb = state.pin_ai_spatial.borrow().orb.clone();
    let Some(origin) = screen_orb_origin(owner, state, target) else {
        hide_orb_instant(state);
        return;
    };
    let orb = match existing_orb {
        Some(o) => Some(o),
        None => OrbWindow::new(owner).ok().map(|created| {
            let rc = Rc::new(created);
            if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
                if s.orb.is_none() {
                    s.orb = Some(rc.clone());
                }
                return s.orb.clone().unwrap_or(rc);
            }
            rc
        }),
    };
    if let Some(orb) = orb {
        let _ = orb.show_at(owner, origin);
    }
}

pub(in crate::desktop) unsafe fn present_in_place_review(owner: HWND, state: &State) {
    hide_orb_instant(state);
    hide_yellow_highlight(state);
    let (comp, need_panel, need_ab) = {
        let Ok(s) = state.pin_ai_spatial.try_borrow() else {
            return;
        };
        (
            s.composer.clone(),
            s.panel.is_none(),
            s.ab_overlay.is_none(),
        )
    };
    if let Some(c) = comp {
        c.hide();
    }
    let created_panel = if need_panel {
        BottomAiPanel::new(owner).ok().map(Rc::new)
    } else {
        None
    };
    let created_ab = if need_ab {
        AbOverlayWindow::new(owner).ok().map(Rc::new)
    } else {
        None
    };
    let (panel, ab) = {
        let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() else {
            return;
        };
        if s.panel.is_none() {
            s.panel = created_panel;
        }
        if s.ab_overlay.is_none() {
            s.ab_overlay = created_ab;
        }
        (s.panel.clone(), s.ab_overlay.clone())
    };
    if !IsWindowVisible(owner).as_bool() {
        return;
    }
    if let Some(ab) = ab {
        let _ = ab.present_over_pin(owner);
    }
    if let Some(p) = panel {
        let _ = p.sync_and_place(owner, state, false, None);
    }
}

pub(in crate::desktop) unsafe fn refresh_ui(owner: HWND, state: &State) {
    // A worker may finish after its pin has been hidden. Keep the new state
    // for follow() without exposing an orphaned popup on the desktop.
    if !IsWindowVisible(owner).as_bool() {
        return;
    }
    let (panel_open, show_ab, panel, ab) = {
        let Ok(s) = state.pin_ai_spatial.try_borrow() else {
            return;
        };
        (
            s.panel_open,
            !s.extra_expand && s.review.is_some(),
            s.panel.clone(),
            s.ab_overlay.clone(),
        )
    };
    if panel_open {
        if let Some(p) = panel {
            let _ = p.sync_and_place(owner, state, false, None);
        }
    } else if let Some(p) = panel {
        p.hide();
    }
    if show_ab {
        if let Some(ab) = ab {
            let _ = ab.present_over_pin(owner);
        }
    } else if let Some(ab) = ab {
        ab.hide();
    }
}

pub(in crate::desktop) unsafe fn moving_positions(
    owner: HWND,
    state: &State,
    proposed: RECT,
    work: RECT,
    ctrl_e_stack: Option<RECT>,
) -> Vec<(HWND, RECT)> {
    let mut out = Vec::new();
    let (orb, comp, panel, ab) = {
        let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() else {
            return out;
        };
        s.pending_hint = None;
        (
            s.orb.clone(),
            s.composer.clone(),
            s.panel_open.then(|| s.panel.clone()).flatten(),
            (!s.extra_expand && s.review.is_some())
                .then(|| s.ab_overlay.clone())
                .flatten(),
        )
    };
    if let Some(orb) = orb {
        orb.hide_instant();
    }
    if let Some(c) = comp {
        hide_yellow_highlight(state);
        c.hide();
    }
    if let Some(p) = panel {
        out.extend(p.moving_rect(owner, state, proposed, work, ctrl_e_stack));
    }
    if let Some(ab) = ab {
        out.extend(ab.moving_rect(owner, proposed));
    }
    out
}

pub(in crate::desktop) unsafe fn follow(owner: HWND, state: &State) {
    // A hide batch also sends WM_WINDOWPOSCHANGED. Never reopen a popup from that callback.
    if !IsWindowVisible(owner).as_bool() {
        return;
    }
    let (panel, ab, orb_target) = {
        let Ok(s) = state.pin_ai_spatial.try_borrow() else {
            return;
        };
        let orb_target = if s.auto_hint {
            s.orb.clone().zip(s.active_target.clone())
        } else {
            None
        };
        (
            s.panel_open.then(|| s.panel.clone()).flatten(),
            (!s.extra_expand && s.review.is_some())
                .then(|| s.ab_overlay.clone())
                .flatten(),
            orb_target,
        )
    };
    if let Some(p) = panel {
        if let Err(error) = p.follow_position(owner, state) {
            eprintln!("native-pin-ai-follow: {error}");
        }
    }
    if let Some(ab) = ab {
        let _ = ab.present_over_pin(owner);
    }
    if let Some((orb, target)) = orb_target {
        if orb.is_visible() {
            if let Some(pt) = screen_orb_origin(owner, state, &target) {
                orb.move_to(owner, pt);
            }
        }
    }
}
