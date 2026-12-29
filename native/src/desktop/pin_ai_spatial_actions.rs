//! Orb-explosion, composer action (`+` spatial picker, exclusive `预设流程`, `2..=6`
//! layer stepper, `@rXXXX` removal), and composer/inline commit handlers.
#[path = "pin_ai_spatial_panel_actions.rs"]
mod panel_actions;
pub(in crate::desktop) use panel_actions::{handle_panel_click, upsert_and_route_task_with_flow};

use super::{
    composer::{
        ComposerPopup, ACT_LAYER_MINUS, ACT_LAYER_PLUS, ACT_PICK_FILE, ACT_PICK_LAYER,
        ACT_PICK_PIN, ACT_PRESET_EXTRACT, ACT_PRESET_FILL, ACT_PRESET_MASK, ACT_PRESET_NONE,
        ACT_PRESET_SPLIT, ACT_REMOVE_REF_BASE,
    },
    hide_yellow_highlight,
    model::{sanitize_ui_prompt, AiTask, TaskStatus},
    panel_window::BottomAiPanel,
    refresh_ui,
    refs::{allocate_uid, choose_local_reference_images, DraftRef, PickMode, RefSource},
    target::{eligible_pin, screen_orb_origin},
};
use crate::{ai_flow_contract::PresetFlow, desktop::State, loom_image_task::MAX_REFS};
use std::rc::Rc;
use windows::Win32::Foundation::HWND;
use zeroize::Zeroizing;

pub(in crate::desktop) unsafe fn on_orb_clicked(owner: HWND, state: &State) {
    if !eligible_pin(state) || super::gate::available(state) != Some(true) {
        super::hide_orb_instant(state);
        return;
    }
    let (orb, target, editor_on_pin, existing_task, existing_comp, existing_panel) = {
        let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() else {
            return;
        };
        let Some(target) = s.active_target.clone() else {
            return;
        };
        if !s.auto_hint || (!s.extra_expand && s.review.is_some()) {
            return;
        }
        let found = s
            .tasks
            .iter()
            .find(|t| t.editable() && t.target.key() == target.key())
            .map(|t| (t.id, (*t.prompt).clone(), t.preset, t.references.clone()));
        s.composer_task_id = if s.editor_on_pin {
            found.as_ref().map(|f| f.0)
        } else {
            None
        };
        s.pending_orb_autoselect = false;
        if let Some((_, ref p, preset, ref refs)) = found {
            s.draft_preset = preset;
            if let PresetFlow::SplitLayers { count } = preset {
                s.draft_split_count = count.clamp(2, 6);
            }
            s.draft_refs = refs.clone();
            s.saved_draft_text = Zeroizing::new(p.clone());
        } else {
            s.draft_preset = PresetFlow::None;
            s.draft_refs.clear();
            s.saved_draft_text = Zeroizing::new(String::new());
            s.pending_orb_autoselect = true;
        }
        (
            s.orb.clone(),
            target,
            s.editor_on_pin,
            found.map(|(_, p, _, _)| p).unwrap_or_default(),
            s.composer.clone(),
            s.panel.clone(),
        )
    };
    if let Some(orb) = orb {
        let _ = orb.take_clicked();
        orb.hide_instant();
    }

    if editor_on_pin {
        let Some(origin) = screen_orb_origin(owner, state, &target) else {
            return;
        };
        let comp = ensure_composer(owner, state, existing_comp);
        let (preset, ref_labels) = read_draft_meta(state);
        if let Some(comp) = comp {
            let _ = comp.open_at(owner, origin, &existing_task, preset, ref_labels);
        }
    } else {
        let panel = match existing_panel {
            Some(p) => Some(p),
            None => BottomAiPanel::new(owner).ok().map(Rc::new),
        };
        let (panel, seed) = {
            let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() else {
                return;
            };
            s.panel_open = true;
            if s.panel.is_none() {
                s.panel = panel;
            }
            let tid = if let Some(existing) = s
                .tasks
                .iter()
                .find(|t| t.editable() && t.target.key() == target.key())
            {
                existing.id
            } else {
                let id = s.next_task_id;
                s.next_task_id += 1;
                let draft_preset = s.draft_preset;
                let draft_refs = s.draft_refs.clone();
                s.tasks.insert(
                    0,
                    AiTask {
                        id,
                        target,
                        prompt: Zeroizing::new(String::new()),
                        preset: draft_preset,
                        references: draft_refs,
                        status: TaskStatus::Editing,
                        failure: None,
                    },
                );
                s.scroll_index = 0;
                id
            };
            s.begin_inline(tid);
            (s.panel.clone(), existing_task)
        };
        if let Some(p) = panel {
            let _ = p.sync_and_place(owner, state, true, Some(&seed));
        }
    }
}

pub(in crate::desktop) unsafe fn ensure_composer(
    owner: HWND,
    state: &State,
    existing: Option<Rc<ComposerPopup>>,
) -> Option<Rc<ComposerPopup>> {
    match existing {
        Some(c) => Some(c),
        None => ComposerPopup::new(owner).ok().map(|created| {
            let rc = Rc::new(created);
            if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
                if s.composer.is_none() {
                    s.composer = Some(rc.clone());
                }
                return s.composer.clone().unwrap_or(rc);
            }
            rc
        }),
    }
}

pub(in crate::desktop) fn read_draft_meta(state: &State) -> (PresetFlow, Vec<(String, String)>) {
    let Ok(s) = state.pin_ai_spatial.try_borrow() else {
        return (PresetFlow::None, Vec::new());
    };
    if let Some(composer) = &s.composer {
        composer.set_mask_hint(
            !s.batch_mode && (state.force_redaction() || s.draft_refs.iter().any(|r| r.private)),
        );
    }
    let labels = s
        .draft_refs
        .iter()
        .map(|r| (r.uid.clone(), r.label.clone()))
        .collect();
    (s.draft_preset, labels)
}

pub(super) unsafe fn on_composer_action(owner: HWND, state: &State, action: usize) {
    hide_yellow_highlight(state);
    match action {
        ACT_PICK_PIN | ACT_PICK_LAYER => {
            let mode = if action == ACT_PICK_PIN {
                PickMode::Pin
            } else {
                PickMode::Layer
            };
            let comp = state
                .pin_ai_spatial
                .try_borrow()
                .ok()
                .and_then(|s| s.composer.clone());
            let cur_text = comp.as_ref().map(|c| c.read_text()).unwrap_or_default();
            if let Some(c) = comp {
                c.hide();
            }
            if let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() {
                s.saved_draft_text = Zeroizing::new(cur_text);
                s.pending_pick_start = Some(mode);
            }
        }
        ACT_PICK_FILE => {
            let (comp, remaining) = {
                let Ok(s) = state.pin_ai_spatial.try_borrow() else {
                    return;
                };
                (
                    s.composer.clone(),
                    MAX_REFS.saturating_sub(s.draft_refs.len()),
                )
            };
            let cur_text = comp.as_ref().map(|c| c.read_text()).unwrap_or_default();
            if let Some(c) = &comp {
                c.hide();
            }
            let files = choose_local_reference_images(owner, state, remaining);
            {
                let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() else {
                    return;
                };
                s.saved_draft_text = Zeroizing::new(cur_text.clone());
                for (label, image) in files {
                    if s.draft_refs.len() >= MAX_REFS {
                        break;
                    }
                    let existing = s.draft_refs.clone();
                    if let Some(uid) = allocate_uid(&mut s.ref_uid_seed, &existing) {
                        s.draft_refs.push(DraftRef {
                            uid,
                            label,
                            source: RefSource::LocalFile,
                            snapshot: image,
                            private: false,
                        });
                    }
                }
            }
            let (preset, ref_labels) = read_draft_meta(state);
            if let Some(c) = comp {
                let origin = c.origin();
                let _ = c.open_at(owner, origin, &cur_text, preset, ref_labels);
            }
        }
        ACT_PRESET_NONE | ACT_PRESET_SPLIT | ACT_PRESET_FILL | ACT_PRESET_EXTRACT
        | ACT_PRESET_MASK | ACT_LAYER_MINUS | ACT_LAYER_PLUS => {
            let comp = {
                let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() else {
                    return;
                };
                match action {
                    ACT_PRESET_NONE => s.draft_preset = PresetFlow::None,
                    ACT_PRESET_SPLIT => {
                        let cnt = s.draft_split_count.clamp(2, 6);
                        s.draft_split_count = cnt;
                        s.draft_preset = PresetFlow::SplitLayers { count: cnt };
                    }
                    ACT_PRESET_FILL => s.draft_preset = PresetFlow::ExtractAndFill,
                    ACT_PRESET_EXTRACT => s.draft_preset = PresetFlow::ExtractSubject,
                    ACT_PRESET_MASK => s.draft_preset = PresetFlow::MaskRedraw,
                    ACT_LAYER_MINUS => {
                        s.draft_split_count = s.draft_split_count.saturating_sub(1).clamp(2, 6);
                        s.draft_preset = PresetFlow::SplitLayers {
                            count: s.draft_split_count,
                        };
                    }
                    ACT_LAYER_PLUS => {
                        s.draft_split_count = (s.draft_split_count + 1).clamp(2, 6);
                        s.draft_preset = PresetFlow::SplitLayers {
                            count: s.draft_split_count,
                        };
                    }
                    _ => {}
                }
                s.composer.clone()
            };
            let (preset, ref_labels) = read_draft_meta(state);
            if let Some(c) = comp {
                let _ = c.sync_controls(owner, preset, ref_labels, true);
            }
        }
        code if code >= ACT_REMOVE_REF_BASE => {
            let idx = code - ACT_REMOVE_REF_BASE;
            let comp = {
                let Ok(mut s) = state.pin_ai_spatial.try_borrow_mut() else {
                    return;
                };
                if idx < s.draft_refs.len() {
                    s.draft_refs.remove(idx);
                }
                s.composer.clone()
            };
            let (preset, ref_labels) = read_draft_meta(state);
            if let Some(c) = comp {
                let _ = c.sync_controls(owner, preset, ref_labels, true);
            }
        }
        _ => {}
    }
}

pub(super) unsafe fn on_composer_submitted(owner: HWND, state: &State) {
    hide_yellow_highlight(state);
    let (comp, target, preset, refs, editing) = {
        let Ok(s) = state.pin_ai_spatial.try_borrow() else {
            return;
        };
        (
            s.composer.clone(),
            s.active_target.clone(),
            s.draft_preset,
            s.draft_refs.clone(),
            s.composer_task_id,
        )
    };
    let Some(comp) = comp.filter(|c| c.is_visible()) else {
        return;
    };
    let hint_drawn = comp.mask_hint_drawn();
    let raw = comp.read_text();
    let fallback = if raw.trim().is_empty() && preset != PresetFlow::None {
        super::composer::layout::preset_label(preset).to_owned()
    } else {
        raw
    };
    let (Some(target), Some(clean)) = (target, sanitize_ui_prompt(&fallback)) else {
        return;
    };
    comp.hide();
    {
        let mut s = state.pin_ai_spatial.borrow_mut();
        s.composer_task_id = None;
        s.saved_draft_text = Zeroizing::new(String::new());
        s.draft_refs.clear();
    }
    upsert_and_route_task_with_flow(
        owner, state, target, clean, preset, refs, hint_drawn, editing,
    );
}

pub(in crate::desktop) unsafe fn on_inline_committed(owner: HWND, state: &State, accepted: bool) {
    let (editing_id, panel) = {
        let Ok(s) = state.pin_ai_spatial.try_borrow() else {
            return;
        };
        (s.editing_task_id, s.panel.clone())
    };
    let raw = panel
        .as_ref()
        .map(|p| p.read_inline_text())
        .unwrap_or_default();
    let Some(tid) = editing_id else {
        return;
    };
    if !accepted {
        {
            let mut s = state.pin_ai_spatial.borrow_mut();
            s.end_inline(false);
            s.tasks.retain(|t| {
                !(t.id == tid && t.status == TaskStatus::Editing && t.prompt.trim().is_empty())
            });
        }
        refresh_ui(owner, state);
        return;
    }
    let Some(clean) = sanitize_ui_prompt(&raw) else {
        return;
    };
    let existing = {
        let mut s = state.pin_ai_spatial.borrow_mut();
        s.end_inline(true);
        s.tasks
            .iter()
            .find(|t| t.id == tid && t.editable())
            .map(|t| (t.target.clone(), t.preset, t.references.clone()))
    };
    if let Some((target, preset, refs)) = existing {
        let hint_drawn = panel.is_some_and(|p| p.mask_hint_drawn());
        upsert_and_route_task_with_flow(
            owner,
            state,
            target,
            clean,
            preset,
            refs,
            hint_drawn,
            Some(tid),
        );
    }
}
