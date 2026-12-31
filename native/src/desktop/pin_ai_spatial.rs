//! Coordinator facade for the Pin Spatial AI workflow (Alt+E Pure-Icon Bottom AI Panel,
//! circular `✦` AI prompt orb, top-level solid `#181e29` AI dialog composer capsule with
//! `+` spatial picker, exclusive `预设流程`, `@rXXXX` dual-index chips, `#ffd438` yellow hover
//! highlight, and in-place A/B approval overlay).
#[path = "pin_ai_ab_overlay.rs"]
pub(in crate::desktop) mod ab_overlay;
#[path = "pin_ai_spatial_actions.rs"]
pub(in crate::desktop) mod actions;
#[path = "pin_ai_composer_window.rs"]
pub(in crate::desktop) mod composer;
#[path = "pin_ai_spatial_follow.rs"]
mod follow;
#[path = "pin_ai_spatial_gate.rs"]
pub(in crate::desktop) mod gate;
#[path = "pin_ai_yellow_highlight.rs"]
pub(in crate::desktop) mod highlight;
#[path = "pin_ai_spatial_model.rs"]
pub(in crate::desktop) mod model;
#[path = "pin_ai_orb_window.rs"]
pub(in crate::desktop) mod orb;
#[path = "pin_ai_panel_layout.rs"]
pub(in crate::desktop) mod panel_layout;
#[path = "pin_ai_panel_paint.rs"]
pub(in crate::desktop) mod panel_paint;
#[path = "pin_ai_panel_window.rs"]
pub(in crate::desktop) mod panel_window;
#[path = "pin_ai_spatial_refs.rs"]
pub(in crate::desktop) mod refs;
#[path = "pin_ai_spatial_target.rs"]
pub(in crate::desktop) mod target;

pub(in crate::desktop) use crate::desktop::application::pin_arrange::compare::spatial_exec as exec;
pub(in crate::desktop) use actions::handle_panel_click;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
pub(in crate::desktop) use actions::on_orb_clicked;
pub(in crate::desktop) use follow::{
    clear_recent_element, dispatch_frame_button, follow, hide_orb_instant, hide_yellow_highlight,
    moving_positions, note_created_element, observe_canvas_selection, present_in_place_review,
    refresh_ui, settle_hint,
};

use crate::ai_flow_contract::PresetFlow;
use ab_overlay::AbOverlayWindow;
use actions::{on_composer_action, on_composer_submitted, on_inline_committed};
use composer::ComposerPopup;
use exec::RunningBatch;
use highlight::YellowHighlightOverlay;
use model::{AiTarget, AiTask, InPlaceReview};
use orb::OrbWindow;
use panel_window::BottomAiPanel;
use refs::{DraftRef, PickMode};
use std::rc::Rc;
use target::eligible_pin;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetFocus, GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{IsChild, MSG, WM_APP, WM_KEYDOWN, WM_SYSKEYDOWN};
use zeroize::Zeroizing;

use super::State;

pub(in crate::desktop) const WM_AI_ORB_CLICKED: u32 = WM_APP + 141;
pub(in crate::desktop) const WM_AI_COMPOSER_SUBMIT: u32 = WM_APP + 142;
pub(in crate::desktop) const WM_AI_INLINE_COMMIT: u32 = WM_APP + 143;
pub(in crate::desktop) const WM_AI_COMPOSER_ACTION: u32 = WM_APP + 144;
pub(in crate::desktop) const WM_AI_REF_HOVER: u32 = WM_APP + 145;

pub(in crate::desktop) struct Session {
    pub auto_hint: bool,
    pub editor_on_pin: bool,
    pub polish_enabled: bool,
    pub batch_mode: bool,
    pub extra_expand: bool,
    pub panel_open: bool,
    pub active_target: Option<AiTarget>,
    pub recent_element: Option<(usize, u64)>,
    pub draft_preset: PresetFlow,
    pub draft_split_count: u8,
    pub draft_refs: Vec<DraftRef>,
    pub saved_draft_text: Zeroizing<String>,
    pub ref_uid_seed: u64,
    pub hovered_ref_idx: Option<usize>,
    pub hover_dirty: bool,
    pub pending_pick_start: Option<PickMode>,
    pub pending_orb_autoselect: bool,
    pub pending_hint: Option<std::time::Instant>,
    pub tasks: Vec<AiTask>,
    pub next_task_id: u64,
    pub editing_task_id: Option<u64>,
    inline_original: Option<Zeroizing<String>>,
    pub composer_task_id: Option<u64>,
    pub scroll_index: usize,
    pub review: Option<InPlaceReview>,
    pub worker: exec::WorkerSlot,
    pub running: Option<RunningBatch>,
    pub apply_requested: bool,
    pub orb: Option<Rc<OrbWindow>>,
    pub composer: Option<Rc<ComposerPopup>>,
    pub panel: Option<Rc<BottomAiPanel>>,
    pub ab_overlay: Option<Rc<AbOverlayWindow>>,
    pub highlight: Option<Rc<YellowHighlightOverlay>>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            auto_hint: true,
            editor_on_pin: true,
            polish_enabled: true,
            batch_mode: false,
            extra_expand: false,
            panel_open: false,
            active_target: None,
            recent_element: None,
            draft_preset: PresetFlow::None,
            draft_split_count: 4,
            draft_refs: Vec::new(),
            saved_draft_text: Zeroizing::new(String::new()),
            ref_uid_seed: 0x8a10,
            hovered_ref_idx: None,
            hover_dirty: false,
            pending_pick_start: None,
            pending_orb_autoselect: false,
            pending_hint: None,
            tasks: Vec::new(),
            next_task_id: 1,
            editing_task_id: None,
            inline_original: None,
            composer_task_id: None,
            scroll_index: 0,
            review: None,
            worker: Default::default(),
            running: None,
            apply_requested: false,
            orb: None,
            composer: None,
            panel: None,
            ab_overlay: None,
            highlight: None,
        }
    }
}

impl Session {
    // The inline EDIT mirrors EN_CHANGE into the row. Keep the last submitted
    // prompt until commit, so Esc cannot silently rewrite a subsequent retry.
    fn begin_inline(&mut self, id: u64) {
        if self.editing_task_id != Some(id) {
            self.end_inline(false);
            self.inline_original = self
                .tasks
                .iter()
                .find(|t| t.id == id && t.status != model::TaskStatus::Editing)
                .map(|t| t.prompt.clone());
            self.editing_task_id = Some(id);
        }
        if let Some(i) = self.tasks.iter().position(|t| t.id == id) {
            self.reveal(i);
        }
    }

    fn end_inline(&mut self, commit: bool) {
        let id = self.editing_task_id.take();
        let saved = self.inline_original.take();
        if let (false, Some(id), Some(prompt)) = (commit, id, saved) {
            if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
                t.prompt = prompt;
            }
        }
    }

    pub(in crate::desktop) fn reveal(&mut self, index: usize) {
        let rows = panel_layout::MAX_VISIBLE_TASKS;
        self.scroll_index = self.scroll_index.min(self.tasks.len().saturating_sub(rows));
        if index < self.scroll_index || index >= self.scroll_index + rows {
            self.scroll_index = index.min(self.tasks.len().saturating_sub(rows));
        }
    }

    pub(in crate::desktop) fn deadline(&self) -> Option<std::time::Instant> {
        self.running
            .as_ref()
            .and_then(|r| r.job.deadline())
            .or_else(|| self.worker.deadline())
    }
}

pub(in crate::desktop) unsafe fn alt_e_key(state: &State, m: &MSG) -> bool {
    if !(m.message == WM_SYSKEYDOWN
        || (m.message == WM_KEYDOWN && GetKeyState(VK_MENU.0 as i32) < 0))
        || !matches!(m.wParam.0 as u8, b'E' | b'e')
        || [VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
            .iter()
            .any(|k| GetKeyState(k.0 as i32) < 0)
        || state.session_end.paused()
        || state.modals.blocked()
        || !eligible_pin(state)
    {
        return false;
    }
    let Some(host) = resolve_owned_host(state, m.hwnd) else {
        return false;
    };
    let _ = toggle_panel(host, state);
    true
}

unsafe fn resolve_owned_host(state: &State, msg_hwnd: HWND) -> Option<HWND> {
    if state.lifetime.owns(msg_hwnd) {
        let focus = GetFocus();
        if focus == msg_hwnd || (focus.is_invalid() && GetActiveWindow() == msg_hwnd) {
            return Some(msg_hwnd);
        }
        return None;
    }
    let panel = state.tool_panel.get();
    let owner = neuro_mini_ui::owner(panel)?;
    if !state.lifetime.owns(owner) {
        return None;
    }
    if msg_hwnd == panel
        || IsChild(panel, msg_hwnd).as_bool()
        || neuro_mini_ui::property_window(panel) == Some(msg_hwnd)
        || neuro_mini_ui::property_contains(panel, msg_hwnd)
    {
        return Some(owner);
    }
    let s = state.pin_ai_spatial.try_borrow().ok()?;
    if s.panel.as_ref().is_some_and(|p| p.contains(msg_hwnd))
        || s.composer.as_ref().is_some_and(|c| c.contains(msg_hwnd))
        || s.ab_overlay.as_ref().is_some_and(|a| a.hwnd() == msg_hwnd)
        || s.orb.as_ref().is_some_and(|o| o.hwnd() == msg_hwnd)
    {
        return Some(owner);
    }
    None
}

pub(in crate::desktop) fn is_ai_text_input(state: &State, hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && state.pin_ai_spatial.try_borrow().is_ok_and(|s| {
            s.composer.as_ref().is_some_and(|c| c.contains(hwnd))
                || s.panel
                    .as_ref()
                    .is_some_and(|p| p.contains(hwnd) && s.editing_task_id.is_some())
        })
}

pub(in crate::desktop) unsafe fn owns_message_window(state: &State, hwnd: HWND) -> bool {
    resolve_owned_host(state, hwnd).is_some()
}

pub(in crate::desktop) unsafe fn toggle_panel(owner: HWND, state: &State) -> Result<()> {
    let is_open = state
        .pin_ai_spatial
        .try_borrow()
        .is_ok_and(|s| s.panel_open);
    if !is_open {
        open_panel(owner, state)
    } else {
        close_panel(state);
        Ok(())
    }
}

pub(in crate::desktop) unsafe fn open_panel(owner: HWND, state: &State) -> Result<()> {
    if !eligible_pin(state) {
        return Ok(());
    }
    let has_panel = state
        .pin_ai_spatial
        .try_borrow()
        .is_ok_and(|s| s.panel.is_some());
    let created = if has_panel {
        None
    } else {
        Some(Rc::new(BottomAiPanel::new(owner)?))
    };
    if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
        s.panel_open = true;
        if s.panel.is_none() {
            s.panel = created;
        }
    }
    refresh_ui(owner, state);
    Ok(())
}

pub(in crate::desktop) unsafe fn close_panel(state: &State) {
    let panel = if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
        s.panel_open = false;
        s.end_inline(false);
        s.panel.clone()
    } else {
        None
    };
    if let Some(p) = panel {
        p.hide();
    }
}

pub(in crate::desktop) unsafe fn dispatch_host_message(
    owner: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
) -> Option<LRESULT> {
    match msg {
        WM_AI_ORB_CLICKED => {
            actions::on_orb_clicked(owner, state);
            Some(LRESULT(0))
        }
        WM_AI_COMPOSER_SUBMIT => {
            on_composer_submitted(owner, state);
            Some(LRESULT(0))
        }
        WM_AI_INLINE_COMMIT => {
            on_inline_committed(owner, state, wp.0 != 0);
            Some(LRESULT(0))
        }
        WM_AI_COMPOSER_ACTION => {
            on_composer_action(owner, state, wp.0);
            Some(LRESULT(0))
        }
        WM_AI_REF_HOVER => {
            if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
                let next = (wp.0 != 0).then(|| wp.0 - 1);
                if s.hovered_ref_idx != next {
                    s.hovered_ref_idx = next;
                    s.hover_dirty = true;
                }
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}
