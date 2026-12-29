//! Task queue routing, smart batch dispatch (`➤`), `一键应用` (`✓`), and per-row approval/toggle
//! handlers for the Alt+E Pure-Icon Bottom AI Panel.
use super::{ensure_composer, on_inline_committed, read_draft_meta};
use crate::{
    ai_flow_contract::PresetFlow,
    desktop::{
        pin_ai_spatial::{
            exec::{start_spatial_job, QueuedExecutionItem},
            hide_orb_instant, hide_yellow_highlight,
            model::{AiTarget, AiTask, TaskFailure, TaskStatus},
            open_panel,
            panel_layout::{HitPart, ToggleKind},
            refresh_ui,
            refs::DraftRef,
            target::screen_orb_origin,
        },
        State,
    },
    loom_image_task::Fault,
};
use windows::Win32::{Foundation::HWND, Graphics::Gdi::InvalidateRect};
use zeroize::Zeroizing;

#[allow(clippy::too_many_arguments)]
pub(in crate::desktop) unsafe fn upsert_and_route_task_with_flow(
    owner: HWND,
    state: &State,
    target: AiTarget,
    prompt: Zeroizing<String>,
    preset: PresetFlow,
    references: Vec<DraftRef>,
    hint_drawn: bool,
    editing: Option<u64>,
) {
    let (tid, batch_mode) = {
        let mut s = state.pin_ai_spatial.borrow_mut();
        s.end_inline(false);
        // A failed preset and a free edit may share the same target. Bind the
        // edit to its row ID, never overwrite an in-flight or reviewed result.
        let (id, index) = if let Some(id) = editing {
            let Some(i) = s
                .tasks
                .iter()
                .position(|t| t.id == id && t.editable() && t.target.key() == target.key())
            else {
                return;
            };
            s.tasks.remove(i);
            (id, i)
        } else {
            let id = s.next_task_id;
            s.next_task_id += 1;
            (id, 0)
        };
        s.tasks.insert(
            index,
            AiTask {
                id,
                target,
                prompt,
                preset,
                references,
                status: TaskStatus::Queued,
                failure: None,
            },
        );
        s.reveal(index);
        (id, s.batch_mode)
    };
    if !batch_mode {
        dispatch(state, Some(tid), TaskStatus::Queued, Some(hint_drawn));
    }
    let _ = open_panel(owner, state);
}

/// Retry is an explicit send of just the failed row, even in batch mode. A
/// failed admission is actionable too; never strand a queued row in direct mode.
fn dispatch(state: &State, only: Option<u64>, status: TaskStatus, hint: Option<bool>) {
    let (items, extra, polish, hint) = {
        let s = state.pin_ai_spatial.borrow();
        let items: Vec<_> = s
            .tasks
            .iter()
            .rev()
            .filter(|t| {
                t.status == status
                    && only.is_none_or(|id| id == t.id)
                    && s.editing_task_id != Some(t.id)
            })
            .map(|t| QueuedExecutionItem {
                task_id: t.id,
                target: t.target.clone(),
                prompt: (*t.prompt).clone(),
                preset: t.preset,
                references: t.references.clone(),
            })
            .collect();
        let hint = hint.unwrap_or_else(|| s.panel.as_ref().is_some_and(|p| p.mask_hint_drawn()));
        (items, s.extra_expand, s.polish_enabled, hint)
    };
    if items.is_empty() {
        return;
    }
    let ids: Vec<_> = items.iter().map(|item| item.task_id).collect();
    let result = start_spatial_job(hint, state, items, extra, polish);
    let mut s = state.pin_ai_spatial.borrow_mut();
    if let Some(i) = s.tasks.iter().position(|t| ids.contains(&t.id)) {
        s.reveal(i);
    }
    for task in s.tasks.iter_mut().filter(|t| ids.contains(&t.id)) {
        match result {
            Ok(()) => {
                task.status = TaskStatus::Running;
                task.failure = None;
            }
            Err(reason) => task.fail(reason),
        }
    }
}

pub(in crate::desktop) unsafe fn handle_panel_click(owner: HWND, state: &State, part: HitPart) {
    match part {
        HitPart::Toggle(kind) => {
            let (mut hide_orb, mut close_comp) = (false, false);
            let (ab_to_hide, comp_to_hide) = {
                let mut s = state.pin_ai_spatial.borrow_mut();
                match kind {
                    ToggleKind::AutoHint => {
                        s.auto_hint = !s.auto_hint;
                        hide_orb = !s.auto_hint;
                    }
                    ToggleKind::EditorOnPin => {
                        s.editor_on_pin = !s.editor_on_pin;
                        close_comp = !s.editor_on_pin;
                    }
                    ToggleKind::FlowPolish => {
                        s.polish_enabled = !s.polish_enabled;
                    }
                    ToggleKind::BatchMode => {
                        s.batch_mode = !s.batch_mode;
                        if let Some(c) = &s.composer {
                            c.set_mask_hint(
                                !s.batch_mode
                                    && (state.force_redaction()
                                        || s.draft_refs.iter().any(|r| r.private)),
                            );
                            let _ = InvalidateRect(Some(c.hwnd()), None, false);
                        }
                    }
                    ToggleKind::ExtraExpand => {
                        s.extra_expand = !s.extra_expand;
                    }
                }
                (
                    s.extra_expand.then(|| s.ab_overlay.clone()).flatten(),
                    close_comp.then(|| s.composer.clone()).flatten(),
                )
            };
            if let Some(ab) = ab_to_hide {
                ab.hide();
            }
            if hide_orb {
                hide_orb_instant(state);
            }
            if let Some(c) = comp_to_hide {
                hide_yellow_highlight(state);
                c.hide();
            }
            refresh_ui(owner, state);
        }
        HitPart::Primary => {
            let in_review = {
                let s = state.pin_ai_spatial.borrow();
                !s.extra_expand && s.review.is_some() && s.tasks.iter().any(AiTask::is_review)
            };
            if in_review {
                state.pin_ai_spatial.borrow_mut().apply_requested = true;
                return;
            }
            if !state.pin_ai_spatial.borrow().batch_mode {
                return;
            }
            dispatch(state, None, TaskStatus::Queued, None);
            refresh_ui(owner, state);
        }
        HitPart::TaskRetry(tid) => {
            dispatch(state, Some(tid), TaskStatus::Failed, None);
            refresh_ui(owner, state);
        }
        HitPart::TaskApprove(tid, approve) => {
            let ab = {
                let mut s = state.pin_ai_spatial.borrow_mut();
                if let Some(t) = s.tasks.iter_mut().find(|t| t.id == tid && t.is_review()) {
                    t.status = TaskStatus::Review { approved: approve };
                }
                let tasks_clone = s.tasks.clone();
                if let Some(rev) = s.review.as_mut() {
                    rev.refresh_composite(&tasks_clone);
                }
                s.ab_overlay.clone()
            };
            if let Some(ab) = ab {
                ab.invalidate();
            }
            refresh_ui(owner, state);
        }
        HitPart::TaskDelete(tid) => {
            let (ab_to_hide, comp_to_hide) = {
                let mut s = state.pin_ai_spatial.borrow_mut();
                if s.running
                    .as_ref()
                    .is_some_and(|batch| batch.task_ids.contains(&tid))
                {
                    // A single request may merge several regions. Cancel the
                    // shared worker and discard even an already returned image;
                    // preserve its other rows for manual retry, never replay.
                    if let Some(batch) = s.running.take() {
                        for t in &mut s.tasks {
                            if batch.task_ids.contains(&t.id) {
                                t.fail(TaskFailure::Loom(Fault::Stopped));
                            }
                        }
                    }
                }
                s.tasks.retain(|t| t.id != tid);
                let comp = if s.composer_task_id == Some(tid) {
                    s.composer_task_id = None;
                    s.draft_refs.clear();
                    s.saved_draft_text = Zeroizing::new(String::new());
                    s.composer.clone()
                } else {
                    None
                };
                if s.editing_task_id == Some(tid) {
                    s.end_inline(false);
                }
                s.scroll_index = s.scroll_index.min(s.tasks.len().saturating_sub(
                    crate::desktop::pin_ai_spatial::panel_layout::MAX_VISIBLE_TASKS,
                ));
                if !s.tasks.iter().any(AiTask::is_review) {
                    s.review = None;
                    (s.ab_overlay.clone(), comp)
                } else {
                    let tasks_clone = s.tasks.clone();
                    if let Some(rev) = s.review.as_mut() {
                        rev.refresh_composite(&tasks_clone);
                    }
                    (None, comp)
                }
            };
            if let Some(c) = comp_to_hide {
                hide_yellow_highlight(state);
                c.hide();
            }
            if let Some(ab) = ab_to_hide {
                ab.hide();
            }
            refresh_ui(owner, state);
        }
        HitPart::TaskLocate(tid) => {
            let target = state
                .pin_ai_spatial
                .borrow()
                .tasks
                .iter()
                .find(|t| t.id == tid)
                .map(|t| t.target.clone());
            if let Some(AiTarget::Controls { indices, .. }) = target {
                if let Ok(mut c) = state.canvas.try_borrow_mut() {
                    let valid: Vec<usize> = indices
                        .into_iter()
                        .filter(|&i| i < c.editor.elements().len())
                        .collect();
                    if !valid.is_empty() {
                        let rev = c.editor.revision();
                        c.selected = Some((valid[0], rev));
                        c.multi_selection = (valid.len() > 1).then_some((valid, rev));
                        let _ = InvalidateRect(Some(owner), None, false);
                    }
                }
            }
        }
        HitPart::TaskPrompt(tid) => {
            let info = {
                let s = state.pin_ai_spatial.borrow();
                s.tasks
                    .iter()
                    .find(|t| t.id == tid && (t.editable() || (t.is_review() && !s.extra_expand)))
                    .map(|t| {
                        (
                            t.target.clone(),
                            (*t.prompt).clone(),
                            t.preset,
                            t.references.clone(),
                            t.is_review() && !s.extra_expand,
                            s.editor_on_pin,
                        )
                    })
            };
            let Some((target, prompt, preset, refs, is_rev, on_pin)) = info else {
                return;
            };
            if is_rev {
                let cur = state
                    .pin_ai_spatial
                    .borrow()
                    .tasks
                    .iter()
                    .find(|t| t.id == tid)
                    .is_some_and(AiTask::is_approved);
                handle_panel_click(owner, state, HitPart::TaskApprove(tid, !cur));
            } else if on_pin {
                let existing_comp = {
                    let mut s = state.pin_ai_spatial.borrow_mut();
                    s.composer_task_id = Some(tid);
                    s.pending_orb_autoselect = false;
                    s.active_target = Some(target.clone());
                    s.saved_draft_text = Zeroizing::new(prompt.clone());
                    s.draft_preset = preset;
                    if let PresetFlow::SplitLayers { count } = preset {
                        s.draft_split_count = count.clamp(2, 6);
                    }
                    s.draft_refs = refs;
                    s.composer.clone()
                };
                // A deleted control can no longer anchor the popup. Keep the
                // original target, but let the owner pin anchor its editor.
                if let Some(origin) = screen_orb_origin(owner, state, &target)
                    .or_else(|| screen_orb_origin(owner, state, &AiTarget::WholePin))
                {
                    let comp = ensure_composer(owner, state, existing_comp);
                    let (preset, ref_labels) = read_draft_meta(state);
                    if let Some(c) = comp {
                        let _ = c.open_at(owner, origin, &prompt, preset, ref_labels);
                    }
                }
            } else {
                let panel = {
                    let mut s = state.pin_ai_spatial.borrow_mut();
                    s.begin_inline(tid);
                    s.panel.clone()
                };
                if let Some(p) = panel {
                    let _ = p.sync_and_place(owner, state, true, Some(&prompt));
                }
            }
        }
        HitPart::TaskCommitEdit(id) => {
            if state.pin_ai_spatial.borrow().editing_task_id == Some(id) {
                on_inline_committed(owner, state, true);
            }
        }
    }
}
