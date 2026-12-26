//! Task queue routing, smart batch dispatch (`➤`), `一键应用` (`✓`), and per-row approval/toggle
//! handlers for the Alt+E Pure-Icon Bottom AI Panel.
use super::{ensure_composer, on_inline_committed, read_draft_meta};
use crate::{
    ai_flow_contract::PresetFlow,
    desktop::{
        pin_ai_spatial::{
            exec::{start_spatial_job, QueuedExecutionItem},
            hide_orb_instant, hide_yellow_highlight,
            model::{AiTarget, AiTask, TaskStatus},
            panel_layout::{HitPart, ToggleKind},
            refresh_ui,
            refs::DraftRef,
            target::screen_orb_origin,
        },
        State,
    },
};
use windows::Win32::{Foundation::HWND, Graphics::Gdi::InvalidateRect};
use zeroize::Zeroizing;

pub(in crate::desktop) unsafe fn upsert_and_route_task_with_flow(
    owner: HWND,
    state: &State,
    target: AiTarget,
    prompt: Zeroizing<String>,
    preset: PresetFlow,
    references: Vec<DraftRef>,
    hint_drawn: bool,
) {
    let (tid, batch_mode, extra_expand, polish_enabled, prompt_str) = {
        let mut s = state.pin_ai_spatial.borrow_mut();
        s.editing_task_id = None;
        let prompt_str = (*prompt).clone();
        let same_slot = preset == PresetFlow::None
            && s.tasks
                .iter()
                .any(|t| t.target.key() == target.key() && t.preset == PresetFlow::None);
        let tid = if same_slot {
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.target.key() == target.key() && t.preset == PresetFlow::None)
                .unwrap();
            t.target = target.clone();
            t.prompt = prompt;
            t.preset = preset;
            t.references = references.clone();
            t.status = TaskStatus::Queued;
            t.id
        } else {
            let id = s.next_task_id;
            s.next_task_id += 1;
            s.tasks.insert(
                0,
                AiTask {
                    id,
                    target: target.clone(),
                    prompt,
                    preset,
                    references: references.clone(),
                    status: TaskStatus::Queued,
                },
            );
            s.scroll_index = 0;
            id
        };
        (
            tid,
            s.batch_mode,
            s.extra_expand,
            s.polish_enabled,
            prompt_str,
        )
    };

    if !batch_mode
        && start_spatial_job(
            hint_drawn,
            state,
            vec![QueuedExecutionItem {
                task_id: tid,
                target,
                prompt: prompt_str,
                preset,
                references,
            }],
            extra_expand,
            polish_enabled,
        )
    {
        if let Some(t) = state
            .pin_ai_spatial
            .borrow_mut()
            .tasks
            .iter_mut()
            .find(|t| t.id == tid)
        {
            t.status = TaskStatus::Running;
        }
    }
    refresh_ui(owner, state);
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
            let (items, extra_expand, polish_enabled) = {
                let s = state.pin_ai_spatial.borrow();
                if !s.batch_mode {
                    return;
                }
                let items: Vec<QueuedExecutionItem> = s
                    .tasks
                    .iter()
                    .rev()
                    .filter(|t| t.status == TaskStatus::Queued)
                    .map(|t| QueuedExecutionItem {
                        task_id: t.id,
                        target: t.target.clone(),
                        prompt: (*t.prompt).clone(),
                        preset: t.preset,
                        references: t.references.clone(),
                    })
                    .collect();
                (items, s.extra_expand, s.polish_enabled)
            };
            let ids: Vec<u64> = items.iter().map(|i| i.task_id).collect();
            let hint_drawn = state
                .pin_ai_spatial
                .borrow()
                .panel
                .as_ref()
                .is_some_and(|p| p.mask_hint_drawn());
            if start_spatial_job(hint_drawn, state, items, extra_expand, polish_enabled) {
                let mut s = state.pin_ai_spatial.borrow_mut();
                for t in &mut s.tasks {
                    if ids.contains(&t.id) {
                        t.status = TaskStatus::Running;
                    }
                }
            }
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
            let ab_to_hide = {
                let mut s = state.pin_ai_spatial.borrow_mut();
                s.tasks.retain(|t| t.id != tid);
                if s.editing_task_id == Some(tid) {
                    s.editing_task_id = None;
                }
                if !s.tasks.iter().any(AiTask::is_review) {
                    s.review = None;
                    s.ab_overlay.clone()
                } else {
                    let tasks_clone = s.tasks.clone();
                    if let Some(rev) = s.review.as_mut() {
                        rev.refresh_composite(&tasks_clone);
                    }
                    None
                }
            };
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
                s.tasks.iter().find(|t| t.id == tid).map(|t| {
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
                    s.active_target = Some(target.clone());
                    s.draft_preset = preset;
                    if let PresetFlow::SplitLayers { count } = preset {
                        s.draft_split_count = count.clamp(2, 6);
                    }
                    s.draft_refs = refs;
                    s.composer.clone()
                };
                if let Some(origin) = screen_orb_origin(owner, state, &target) {
                    let comp = ensure_composer(owner, state, existing_comp);
                    let (preset, ref_labels) = read_draft_meta(state);
                    if let Some(c) = comp {
                        let _ = c.open_at(owner, origin, &prompt, preset, ref_labels);
                    }
                }
            } else {
                let panel = {
                    let mut s = state.pin_ai_spatial.borrow_mut();
                    s.editing_task_id = Some(tid);
                    s.panel.clone()
                };
                if let Some(p) = panel {
                    let _ = p.sync_and_place(owner, state, true, Some(&prompt));
                }
            }
        }
        HitPart::TaskCommitEdit(_) => on_inline_committed(owner, state, true),
    }
}
