//! UI-thread settlement for completed Spatial AI deliveries: direct Godot Layer Tree mounting,
//! independent multi-Pin spawning, in-place A/B wipe review, `一键应用` commit, and `额外展开`
//! New Pin + A/B compare node spawning.
use super::{cleanup, SpatialDelivery};
use crate::{
    ai_flow_contract::FlowOutcome,
    desktop::{
        application::{self, Application},
        capability_selection, document_state,
        pin_ai_spatial::{
            self,
            model::{TaskFailure, TaskStatus},
        },
        tool_panel, State,
    },
    editor::DocumentStamp,
    loom_image_task::{Candidate, Fault, Kind},
};
use windows::core::Result;
use windows::Win32::Foundation::{E_ABORT, E_INVALIDARG, E_NOTIMPL, HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SW_SHOWNOACTIVATE,
};

const COMPARE_ART_ID: &str = "neuro.official/image-ab-compare";

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_ai_spatial_status_tests.rs"]
mod status_tests;

pub(in crate::desktop) unsafe fn poll_application(app: &mut Application, visible: bool) {
    app.poll_spatial_ai_cross_pin();
    let requested = app
        .documents
        .iter()
        .any(|d| d.state.pin_ai_spatial.borrow().pending_hint.is_some());
    let ready = pin_ai_spatial::gate::poll(&mut app.authorization.borrow_mut(), requested, || {
        app.execution_wake.callback()
    });

    let mut deliveries: Vec<(HWND, Vec<u64>, SpatialDelivery)> = Vec::new();
    let mut applies: Vec<HWND> = Vec::new();

    for doc in &app.documents {
        if !doc.is_alive() {
            continue;
        }
        pin_ai_spatial::settle_hint(doc.window.0, &doc.state, ready);
        let mut s = doc.state.pin_ai_spatial.borrow_mut();
        if s.apply_requested {
            s.apply_requested = false;
            applies.push(doc.window.0);
        }
        let polled = s.running.as_mut().and_then(|r| r.job.poll());
        if let Some(outcome) = polled {
            let running = s.running.take();
            let ids = running
                .as_ref()
                .map(|r| r.task_ids.clone())
                .unwrap_or_default();
            match outcome {
                Ok(Ok(delivery)) => deliveries.push((doc.window.0, ids, delivery)),
                _ => {
                    drop(s);
                    fail_tasks(doc.window.0, &doc.state, &ids, TaskFailure::Worker);
                }
            }
        }
    }

    for (hwnd, ids, delivery) in deliveries {
        settle_delivery(app, hwnd, &ids, delivery, visible);
    }
    for hwnd in applies {
        cleanup::execute_apply_all(app, hwnd);
    }
}

unsafe fn settle_delivery(
    app: &mut Application,
    hwnd: HWND,
    all_ids: &[u64],
    delivery: SpatialDelivery,
    visible: bool,
) {
    let Some(doc_idx) = app
        .documents
        .iter()
        .position(|d| d.window.0 == hwnd && d.is_alive())
    else {
        return;
    };
    let state = &app.documents[doc_idx].state;
    let groups = match delivery.groups {
        Ok(groups) if !groups.is_empty() => groups,
        Ok(_) => return fail_tasks(hwnd, state, all_ids, TaskFailure::Loom(Fault::Invalid)),
        Err(fault) => return fail_tasks(hwnd, state, all_ids, TaskFailure::Loom(fault)),
    };
    let Some(clean_base) = delivery.clean_base else {
        fail_tasks(hwnd, state, all_ids, TaskFailure::Worker);
        return;
    };
    if !delivery.evidence.current(state) {
        fail_tasks(hwnd, state, all_ids, TaskFailure::Source);
        return;
    }

    let use_extra_expand = {
        let s = app.documents[doc_idx].state.pin_ai_spatial.borrow();
        s.extra_expand || delivery.extra_expand
    };

    let mut review_items = Vec::new();

    for group in groups {
        let group_ids: Vec<u64> = group.task_items.iter().map(|(id, ..)| *id).collect();
        match group.outcome {
            FlowOutcome::SceneLayers {
                background,
                foregrounds,
            } => {
                let planes: Vec<_> = core::iter::once(background.pixels)
                    .chain(foregrounds.into_iter().map(|i| i.pixels))
                    .collect();
                let cand = Candidate {
                    size: (background.width, background.height),
                    kind: Kind::Layers,
                    images: planes,
                    new_pin: use_extra_expand,
                };
                let status = cleanup::mount(
                    app,
                    hwnd,
                    delivery.stamp.clone(),
                    cand,
                    &group.cleanup,
                    visible,
                );
                mark_tasks_status(app, hwnd, &group_ids, status);
            }
            FlowOutcome::ExtractAndInpaint {
                background,
                extracted,
            } => {
                let cand = Candidate {
                    size: (background.width, background.height),
                    kind: Kind::ExtractAndFill,
                    images: vec![background.pixels, extracted.pixels],
                    new_pin: use_extra_expand,
                };
                let status = cleanup::mount(
                    app,
                    hwnd,
                    delivery.stamp.clone(),
                    cand,
                    &group.cleanup,
                    visible,
                );
                mark_tasks_status(app, hwnd, &group_ids, status);
            }
            FlowOutcome::IndependentPins { images } => {
                let mut ok = !images.is_empty();
                for img in images {
                    let cand = Candidate {
                        size: (img.width, img.height),
                        kind: Kind::Edit,
                        images: vec![img.pixels],
                        new_pin: true,
                    };
                    if application::pin_layer_actions::commit_spatial_new_pin(
                        app,
                        hwnd,
                        delivery.stamp.clone(),
                        cand,
                    )
                    .is_err()
                    {
                        ok = false;
                    }
                }
                mark_tasks_status(
                    app,
                    hwnd,
                    &group_ids,
                    if ok {
                        TaskStatus::DoneExpanded
                    } else {
                        TaskStatus::Failed
                    },
                );
            }
            FlowOutcome::ExtractedSubject { subject } => {
                let cand = Candidate {
                    size: (subject.width, subject.height),
                    kind: Kind::Extract,
                    images: vec![subject.pixels],
                    new_pin: true,
                };
                let ok = application::pin_layer_actions::commit_spatial_new_pin(
                    app,
                    hwnd,
                    delivery.stamp.clone(),
                    cand,
                )
                .is_ok();
                mark_tasks_status(
                    app,
                    hwnd,
                    &group_ids,
                    if ok {
                        TaskStatus::DoneExpanded
                    } else {
                        TaskStatus::Failed
                    },
                );
            }
            FlowOutcome::CanvasEdit { edited } => {
                if use_extra_expand {
                    let cand = Candidate {
                        size: (edited.width, edited.height),
                        kind: Kind::Edit,
                        images: vec![edited.pixels],
                        new_pin: true,
                    };
                    let ok = app
                        .spawn_spatial_ai_expanded_nodes(
                            hwnd,
                            delivery.stamp.clone(),
                            cand,
                            visible,
                        )
                        .is_ok();
                    mark_tasks_status(
                        app,
                        hwnd,
                        &group_ids,
                        if ok {
                            TaskStatus::DoneExpanded
                        } else {
                            TaskStatus::Failed
                        },
                    );
                } else {
                    review_items.extend(cleanup::outputs(group.task_items, edited, group.cleanup));
                }
            }
        }
    }

    if !review_items.is_empty() {
        if let Some(doc) = app
            .documents
            .iter()
            .find(|d| d.window.0 == hwnd && d.is_alive())
        {
            cleanup::present(
                hwnd,
                &doc.state,
                delivery.stamp,
                delivery.evidence,
                clean_base,
                delivery.guide,
                review_items,
            );
        }
    }
}

unsafe fn fail_tasks(hwnd: HWND, state: &State, ids: &[u64], reason: TaskFailure) {
    if matches!(
        reason,
        TaskFailure::Loom(Fault::Offline | Fault::Denied | Fault::Changed)
    ) {
        state.authorization.borrow_mut().ai_gate.invalidate();
        pin_ai_spatial::hide_orb_instant(state);
    }
    let mut s = state.pin_ai_spatial.borrow_mut();
    let Some(index) = s.tasks.iter().position(|t| ids.contains(&t.id)) else {
        return;
    };
    for t in &mut s.tasks {
        if ids.contains(&t.id) {
            t.fail(reason);
        }
    }
    s.reveal(index);
    drop(s);
    let _ = pin_ai_spatial::open_panel(hwnd, state);
}

unsafe fn mark_tasks_status(app: &Application, hwnd: HWND, ids: &[u64], status: TaskStatus) {
    if let Some(doc) = app
        .documents
        .iter()
        .find(|d| d.window.0 == hwnd && d.is_alive())
    {
        if status == TaskStatus::Failed {
            return fail_tasks(hwnd, &doc.state, ids, TaskFailure::Apply);
        }
        {
            let mut s = doc.state.pin_ai_spatial.borrow_mut();
            for t in &mut s.tasks {
                if ids.contains(&t.id) {
                    t.status = status;
                    t.failure = None;
                }
            }
        }
        pin_ai_spatial::refresh_ui(doc.window.0, &doc.state);
    }
}

impl Application {
    pub(super) unsafe fn spawn_spatial_ai_expanded_nodes(
        &mut self,
        source_hwnd: HWND,
        stamp: DocumentStamp,
        candidate: Candidate,
        visible: bool,
    ) -> Result<()> {
        let new_hwnd = application::pin_layer_actions::commit_spatial_new_pin(
            self,
            source_hwnd,
            stamp,
            candidate,
        )?;

        let mut src_rc = RECT::default();
        let mut new_rc = RECT::default();
        if GetWindowRect(source_hwnd, &mut src_rc).is_ok()
            && GetWindowRect(new_hwnd, &mut new_rc).is_ok()
        {
            let work = crate::desktop::tool_panel::position::work_area(&src_rc)?;
            let nw = new_rc.right - new_rc.left;
            let nh = new_rc.bottom - new_rc.top;
            let nx = (src_rc.right + 28).clamp(work.left, (work.right - nw).max(work.left));
            let ny = src_rc.top.clamp(work.top, (work.bottom - nh).max(work.top));
            let _ = SetWindowPos(
                new_hwnd,
                None,
                nx,
                ny,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            tool_panel::refresh(new_hwnd);
        }

        if self
            .try_spawn_workspace_ab_compare_art(source_hwnd, new_hwnd, visible)
            .is_ok()
        {
            return Ok(());
        }
        self.open_bundled_pin_compare(source_hwnd, new_hwnd)
    }

    unsafe fn try_spawn_workspace_ab_compare_art(
        &mut self,
        source_hwnd: HWND,
        new_hwnd: HWND,
        visible: bool,
    ) -> Result<()> {
        let catalog = self
            .catalog
            .borrow()
            .loaded
            .clone()
            .ok_or_else(|| windows::core::Error::from(E_NOTIMPL))?;
        let index = (0..catalog.handshake.arts().len())
            .find(|&i| {
                catalog
                    .handshake
                    .capability(i)
                    .is_some_and(|a| a.enabled && a.id == COMPARE_ART_ID)
            })
            .ok_or_else(|| windows::core::Error::from(E_NOTIMPL))?;
        let art = catalog
            .handshake
            .capability(index)
            .ok_or_else(|| windows::core::Error::from(E_NOTIMPL))?;
        let [port_a, port_b] = art
            .image_wipe_inputs()
            .ok_or_else(|| windows::core::Error::from(E_NOTIMPL))?
            .map(str::to_owned);

        let src_unit = self
            .documents
            .iter()
            .find(|d| d.window.0 == source_hwnd && d.is_alive())
            .map(|d| d.state.unit_id.clone())
            .ok_or_else(|| windows::core::Error::from(E_ABORT))?;
        let new_unit = self
            .documents
            .iter()
            .find(|d| d.window.0 == new_hwnd && d.is_alive())
            .map(|d| d.state.unit_id.clone())
            .ok_or_else(|| windows::core::Error::from(E_ABORT))?;

        let parameters = crate::loom_parameter_state::Parameters::new(&art)
            .map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
        let execution = art.execution_config(None);

        let mut anchor = RECT::default();
        GetWindowRect(new_hwnd, &mut anchor)?;
        let frame = application::add_art::child_frame(
            anchor,
            anchor.left,
            anchor.bottom.saturating_add(36),
        );

        let state = State::new(None, true)?;
        let compare_unit = state.unit_id.clone();
        *state.selected_art.borrow_mut() = Some(capability_selection::Selection {
            execution,
            identity: document_state::new_unit_id()?,
            catalog,
            parameters,
        });

        let mut workspace = self.workspace.clone();
        workspace
            .add_units([compare_unit.clone()])
            .map_err(|_| windows::core::Error::from(E_ABORT))?;
        for (from_u, to_p) in [(src_unit.clone(), port_a), (new_unit.clone(), port_b)] {
            workspace
                .connect(crate::workspace::Link {
                    id: document_state::new_unit_id()?,
                    from_unit: from_u,
                    from_port: "output".to_owned(),
                    to_unit: compare_unit.clone(),
                    to_port: to_p,
                })
                .map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
        }

        let document = self.prepare_window_at(state, visible, frame)?;
        let hwnd = document.window.0;
        self.workspace = workspace;
        self.capture_windows
            .borrow_mut()
            .extend([hwnd, document.panel.0]);
        self.documents.push(document);
        self.saved_state = None;
        self.display_cache.borrow_mut().take();
        self.propagate_created_child(&src_unit);
        self.propagate_created_child(&new_unit);
        if visible {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }
}
