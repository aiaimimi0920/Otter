//! Background Loom AI flow worker submission (`run_flow_execution` + `plan_batch_groups`)
//! and compact 1-step privacy redaction confirmation for O2 Spatial AI.
#[path = "pin_ai_dual_capture.rs"]
mod capture;
#[path = "pin_ai_spatial_cleanup.rs"]
mod cleanup;
#[path = "pin_ai_spatial_settle.rs"]
mod settle;
pub(in crate::desktop) use settle::poll_application;

use crate::{
    ai_flow_contract::{plan_batch_groups, BatchTaskSpec, FlowOutcome, PresetFlow},
    ai_flow_scene::FlowCleanup,
    ai_flow_verify::{run_flow_execution, FlowRequest},
    desktop::{
        image::Image,
        pin_ai_spatial::{
            model::{build_region_mask, sanitize_wire_prompt, AiTarget},
            refs::DraftRef,
        },
        pin_palette_source::{Evidence, Source},
        popup_frozen_worker::{Job, Slot},
        State,
    },
    device_request_cancel::Cancel,
    editor::DocumentStamp,
    loom_image_task::{Fault, Target, MAX_SIDE},
};
use std::sync::Arc;
use windows::{core::Result, Win32::Foundation::*};
use zeroize::Zeroizing;

pub(in crate::desktop) type WorkerSlot = Slot<Result<SpatialDelivery>>;

#[derive(Clone)]
pub(in crate::desktop) struct QueuedExecutionItem {
    pub task_id: u64,
    pub target: AiTarget,
    pub prompt: String,
    pub preset: PresetFlow,
    pub references: Vec<DraftRef>,
}

pub(in crate::desktop) struct GroupDelivery {
    pub task_items: Vec<(u64, Option<[u32; 4]>, Vec<String>)>,
    pub cleanup: FlowCleanup,
    pub outcome: FlowOutcome,
}

pub(in crate::desktop) struct SpatialDelivery {
    pub stamp: DocumentStamp,
    pub evidence: Evidence,
    pub extra_expand: bool,
    pub clean_base: Option<Image>,
    pub guide: Option<Image>,
    pub groups: std::result::Result<Vec<GroupDelivery>, Fault>,
}

pub(in crate::desktop) struct RunningBatch {
    pub task_ids: Vec<u64>,
    pub cancel: Arc<Cancel>,
    pub job: Job<Result<SpatialDelivery>>,
}

impl Drop for RunningBatch {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Start one background spatial AI execution batch (either single direct task or smart-grouped batch)
/// on `state.pin_ai_spatial.worker`. Never blocks the UI message pump.
pub(in crate::desktop) fn start_spatial_job(
    owner: HWND,
    state: &State,
    items: Vec<QueuedExecutionItem>,
    extra_expand: bool,
    polish_enabled: bool,
) -> bool {
    if items.is_empty() {
        return false;
    }
    let worker = {
        let s = state.pin_ai_spatial.borrow();
        s.worker.reap();
        if !s.worker.is_idle() {
            return false;
        }
        s.worker.clone()
    };

    let requires_redaction_confirm = state.force_redaction()
        || items
            .iter()
            .any(|it| it.references.iter().any(|r| r.private));
    if requires_redaction_confirm && !confirm_redaction_once(owner) {
        return false;
    }

    let Some((source, evidence)) = Source::capture_document(state) else {
        return false;
    };
    let frame = capture::Frame(source.bounds);
    let scene_manifest = capture::capture(state, frame);
    let c = state.canvas.borrow();
    let stamp = c.editor.document_stamp();

    let cancel = Arc::new(Cancel::new());
    let stop = cancel.clone();
    let task_ids: Vec<u64> = items.iter().map(|i| i.task_id).collect();

    let batch_specs: Vec<BatchTaskSpec> = items
        .into_iter()
        .filter_map(|it| {
            let clean = sanitize_wire_prompt(&it.prompt)?;
            let (targeted_annotation_ids, region) = frame.target(&it.target, &c.editor);
            Some(BatchTaskSpec {
                targeted_annotation_ids,
                task_id: it.task_id,
                pin_id: 1,
                preset: it.preset,
                prompt: (*clean).clone(),
                region,
                references: it.references.iter().map(DraftRef::to_entry).collect(),
            })
        })
        .collect();
    drop(c);
    if batch_specs.len() != task_ids.len() {
        return false;
    }

    let job_res = worker.start_output("otter-spatial-ai-task", move |_| {
        let mut captured_original: Option<Image> = None;
        let mut guide = None;
        let groups = (|| -> std::result::Result<Vec<GroupDelivery>, Fault> {
            let target = Target::discover(&stop)?;
            let (original, composited) = source.compose_dual(stop.flag()).map_err(|_| {
                if stop.is_stopped() {
                    Fault::Stopped
                } else {
                    Fault::Limit
                }
            })?;
            guide = composited;
            let size = (original.width, original.height);
            if size.0 == 0 || size.1 == 0 || size.0.max(size.1) > MAX_SIDE {
                return Err(Fault::Limit);
            }
            captured_original = Some(original.clone());

            // An unmasked combined raster cannot later be separated by approval.
            // Only merge in-place tasks whose direct masks are independently applicable.
            let plans = if extra_expand
                || (!polish_enabled && cleanup::separable(&batch_specs, &scene_manifest, size))
            {
                plan_batch_groups(&batch_specs)
            } else {
                batch_specs
                    .iter()
                    .flat_map(|t| plan_batch_groups(std::slice::from_ref(t)))
                    .collect()
            };
            let mut results = Vec::with_capacity(plans.len());
            for plan in plans {
                let raw_prompt = plan.prompt?;
                let mask = match (plan.preset, &plan.regions) {
                    (PresetFlow::MaskRedraw, Some(regs)) => {
                        Some(build_region_mask(size, regs).ok_or(Fault::Invalid)?)
                    }
                    (PresetFlow::MaskRedraw, None) => return Err(Fault::Invalid),
                    (PresetFlow::None, Some(regs)) => build_region_mask(size, regs),
                    _ => None,
                };
                let req = FlowRequest {
                    base_image: original.clone(),
                    composited_guide: guide.clone(),
                    scene_manifest: scene_manifest.with_targeted_ids(&plan.targeted_annotation_ids),
                    references: plan.references,
                    mask,
                    prompt: Zeroizing::new(raw_prompt),
                    preset: plan.preset,
                    polish_enabled,
                    reviewed: requires_redaction_confirm,
                };
                let execution = run_flow_execution(&target, req, &stop, || !stop.is_stopped())?;
                let task_items = batch_specs
                    .iter()
                    .filter(|t| plan.task_ids.contains(&t.task_id))
                    .map(|t| {
                        (
                            t.task_id,
                            cleanup::review_region(t.region, &execution.cleanup),
                            t.targeted_annotation_ids.clone(),
                        )
                    })
                    .collect();
                results.push(GroupDelivery {
                    task_items,
                    outcome: execution.outcome,
                    cleanup: execution.cleanup,
                });
            }
            Ok(results)
        })();

        Ok(SpatialDelivery {
            stamp,
            evidence,
            extra_expand,
            clean_base: captured_original,
            guide,
            groups,
        })
    });

    match job_res {
        Ok(job) => {
            let mut s = state.pin_ai_spatial.borrow_mut();
            s.running = Some(RunningBatch {
                task_ids,
                cancel,
                job,
            });
            true
        }
        Err(_) => false,
    }
}

fn confirm_redaction_once(owner: HWND) -> bool {
    #[cfg(test)]
    {
        let _ = owner;
        true
    }
    #[cfg(not(test))]
    unsafe {
        use crate::{desktop::modal_message, ui_text::text as tr};
        use windows::Win32::UI::WindowsAndMessaging::{IDOK, MB_ICONINFORMATION, MB_OKCANCEL};
        modal_message::show(
            Some(owner),
            tr("pin-ai-redaction-confirm"),
            tr("pin-ai-title"),
            MB_OKCANCEL | MB_ICONINFORMATION,
        ) == IDOK
    }
}
