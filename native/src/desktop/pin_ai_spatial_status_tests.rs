//! Exercise the real pin and its child controls on a private desktop. All sends
//! are offline or use local worker completions; no service or model is invoked.
use super::{poll_application, settle_delivery};
use crate::{
    ai_flow_contract::{FlowOutcome, PresetFlow},
    desktop::{
        application::Application,
        document_window::DocumentWindow,
        image::Image,
        pin_ai_spatial::{
            self as spatial,
            actions::upsert_and_route_task_with_flow,
            exec::{GroupDelivery, RunningBatch, SpatialDelivery},
            handle_panel_click as click,
            model::{AiTarget, TaskFailure, TaskStatus},
            panel_layout::{HitPart, ToggleKind},
            refs::{DraftRef, RefSource},
        },
        pin_palette_source::Source,
        workspace_window_fixture, Apartment, State,
    },
    device_request_cancel::Cancel,
    loom_image_task::Fault,
    pin_geometry::PinRect,
    ui_text::text as tr,
};
use std::sync::Arc;
use windows::core::{w, Error};
use windows::Win32::Foundation::{E_FAIL, HWND, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, IsWindowVisible, SetWindowTextW, SW_SHOWNORMAL,
};
use zeroize::Zeroizing;

fn image(c: u8) -> Image {
    Image {
        width: 320,
        height: 180,
        pixels: [c, 0, 0, 255].repeat(320 * 180).into(),
    }
}

fn with_pin(test: impl FnOnce(&mut Application, HWND) + Send + 'static) {
    workspace_window_fixture::with_private_input_desktop(move || unsafe {
        let _apt = Apartment::new().unwrap();
        let instance = workspace_window_fixture::register();
        let doc = DocumentWindow::create_at(
            instance,
            State::new(Some(image(40)), true).unwrap(),
            PinRect {
                x: 80,
                y: 100,
                width: 320,
                height: 180,
            },
        )
        .unwrap();
        let mut app = Application::new(instance, doc);
        app.documents[0].show_content(SW_SHOWNORMAL);
        let owner = app.documents[0].window.0;
        app.authorization.borrow_mut().connected = false;
        test(&mut app, owner);
    });
}

unsafe fn submit(owner: HWND, state: &State, prompt: &str) -> u64 {
    upsert_and_route_task_with_flow(
        owner,
        state,
        AiTarget::WholePin,
        Zeroizing::new(prompt.to_owned()),
        PresetFlow::None,
        vec![],
        true,
        None,
    );
    let s = state.pin_ai_spatial.borrow();
    assert!(s.panel_open && IsWindowVisible(s.panel.as_ref().unwrap().hwnd()).as_bool());
    s.tasks[0].id
}

#[test]
fn spatial_ai_hwnds_cancel_inline_reedit_keeps_failed_prompt_for_retry() {
    with_pin(|app, owner| unsafe {
        let st = &app.documents[0].state;
        let id = submit(owner, st, "original");
        click(owner, st, HitPart::Toggle(ToggleKind::EditorOnPin));
        click(owner, st, HitPart::TaskPrompt(id));
        let hwnd = st.pin_ai_spatial.borrow().panel.as_ref().unwrap().hwnd();
        let edit = FindWindowExW(Some(hwnd), None, w!("EDIT"), None).unwrap();
        assert!(IsWindowVisible(edit).as_bool());
        SetWindowTextW(edit, w!("discarded")).unwrap();
        spatial::dispatch_host_message(owner, st, spatial::WM_AI_INLINE_COMMIT, WPARAM(0)).unwrap();
        click(owner, st, HitPart::TaskRetry(id));
        let s = st.pin_ai_spatial.borrow();
        assert_eq!(s.tasks.len(), 1);
        assert_eq!(&*s.tasks[0].prompt, "original");
        assert_eq!(s.tasks[0].failure, Some(TaskFailure::Loom(Fault::Offline)));
        assert!(s.editing_task_id.is_none());
    });
}

#[test]
fn spatial_ai_hwnds_offline_retry_reedit_and_remove_keep_the_original_row() {
    with_pin(|app, owner| unsafe {
        let st = &app.documents[0].state;
        let preset = PresetFlow::SplitLayers { count: 5 };
        let reference = DraftRef {
            uid: "@r8a10".into(),
            label: "Sample".into(),
            source: RefSource::LocalFile,
            snapshot: image(30),
            private: false,
        };
        upsert_and_route_task_with_flow(
            owner,
            st,
            AiTarget::WholePin,
            Zeroizing::new("earlier".into()),
            preset,
            vec![reference],
            true,
            None,
        );
        let id = {
            let s = st.pin_ai_spatial.borrow();
            assert!(s.panel_open && IsWindowVisible(s.panel.as_ref().unwrap().hwnd()).as_bool());
            assert_eq!(s.tasks.len(), 1);
            assert_eq!(
                s.tasks[0].failure_reason(),
                Some(tr("pin-ai-error-offline"))
            );
            s.tasks[0].id
        };
        click(owner, st, HitPart::Toggle(ToggleKind::BatchMode));
        let other = submit(owner, st, "queued");
        st.pin_ai_spatial.borrow_mut().tasks[1].fail(TaskFailure::Loom(Fault::Timeout));
        click(owner, st, HitPart::TaskRetry(id));
        {
            let s = st.pin_ai_spatial.borrow();
            assert_eq!(s.tasks.len(), 2);
            assert_eq!(s.tasks[0].status, TaskStatus::Queued);
            assert_eq!(
                s.tasks[1].failure_reason(),
                Some(tr("pin-ai-error-offline"))
            );
            assert!(s.running.is_none());
        }
        click(owner, st, HitPart::TaskPrompt(id));
        let edit = {
            let s = st.pin_ai_spatial.borrow();
            let c = s.composer.as_ref().unwrap();
            assert!(c.is_visible());
            assert_eq!(c.read_text(), "earlier");
            assert_eq!(s.draft_preset, preset);
            assert_eq!(s.draft_refs[0].uid, "@r8a10");
            FindWindowExW(Some(c.hwnd()), None, w!("EDIT"), None).unwrap()
        };
        SetWindowTextW(edit, w!("revised")).unwrap();
        spatial::close_panel(st);
        for _ in 0..2 {
            spatial::dispatch_host_message(owner, st, spatial::WM_AI_COMPOSER_SUBMIT, WPARAM(0))
                .unwrap();
        }
        {
            let s = st.pin_ai_spatial.borrow();
            assert!(s.panel_open && IsWindowVisible(s.panel.as_ref().unwrap().hwnd()).as_bool());
            assert_eq!(s.tasks.len(), 2);
            let t = &s.tasks[1];
            assert_eq!((t.id, t.preset, t.status), (id, preset, TaskStatus::Queued));
            assert_eq!(&*t.prompt, "revised");
            assert_eq!(t.references[0].uid, "@r8a10");
            assert!(t.failure.is_none());
        }
        click(owner, st, HitPart::Primary);
        assert!(st
            .pin_ai_spatial
            .borrow()
            .tasks
            .iter()
            .all(|t| t.failure == Some(TaskFailure::Loom(Fault::Offline))));
        click(owner, st, HitPart::TaskDelete(id));
        let s = st.pin_ai_spatial.borrow();
        assert_eq!(s.tasks.len(), 1);
        assert_eq!(s.tasks[0].id, other);
        assert_eq!(&*s.tasks[0].prompt, "queued");
    });
}

fn delivery(state: &State, groups: Result<Vec<GroupDelivery>, Fault>) -> SpatialDelivery {
    let (_, evidence) = Source::capture_document(state).unwrap();
    SpatialDelivery {
        stamp: state.canvas.borrow().editor.document_stamp(),
        evidence,
        extra_expand: false,
        clean_base: groups.is_ok().then(|| image(40)),
        guide: None,
        groups,
    }
}

#[test]
fn spatial_ai_hwnds_fault_before_capture_reopens_and_reveals_a_safe_reason() {
    with_pin(|app, owner| unsafe {
        let st = &app.documents[0].state;
        click(owner, st, HitPart::Toggle(ToggleKind::BatchMode));
        let id = submit(owner, st, "private draft");
        for _ in 0..5 {
            submit(owner, st, "untouched");
        }
        for (fault, key) in [
            (Fault::Offline, "pin-ai-error-offline"),
            (Fault::Denied, "pin-ai-error-denied"),
            (Fault::Changed, "pin-ai-error-changed"),
            (Fault::Invalid, "pin-ai-error-invalid"),
            (Fault::Limit, "pin-ai-error-limit"),
            (Fault::Unknown, "pin-ai-error-unknown"),
            (Fault::Stopped, "pin-ai-error-stopped"),
            (Fault::Timeout, "pin-ai-error-timeout"),
            (Fault::Failed, "pin-ai-error-failed"),
        ] {
            let st = &app.documents[0].state;
            spatial::close_panel(st);
            {
                let mut s = st.pin_ai_spatial.borrow_mut();
                s.scroll_index = 0;
                s.tasks[5].status = TaskStatus::Running;
                s.tasks[5].failure = None;
            }
            let d = delivery(st, Err(fault));
            settle_delivery(app, owner, &[id], d, true);
            let s = app.documents[0].state.pin_ai_spatial.borrow();
            assert!(s.panel_open && IsWindowVisible(s.panel.as_ref().unwrap().hwnd()).as_bool());
            assert_eq!(s.scroll_index, 2);
            assert!(s.tasks[..5].iter().all(|t| t.status == TaskStatus::Queued));
            assert_eq!(s.tasks[5].status, TaskStatus::Failed);
            assert_eq!(&*s.tasks[5].prompt, "private draft");
            assert_eq!(s.tasks[5].failure_reason(), Some(tr(key)), "{fault:?}");
            assert!(!tr(key).is_empty() && tr(key) != key);
        }
    });
}

#[test]
fn spatial_ai_hwnds_cancel_discards_even_a_finished_batch_and_preserves_other_rows() {
    with_pin(|app, owner| unsafe {
        let st = &app.documents[0].state;
        click(owner, st, HitPart::Toggle(ToggleKind::BatchMode));
        let first = submit(owner, st, "first");
        let second = submit(owner, st, "second");
        let cancel = Arc::new(Cancel::new());
        {
            let mut s = st.pin_ai_spatial.borrow_mut();
            let job = s
                .worker
                .start("otter-test-dropped-batch", None, |_| {
                    Err(Error::from(E_FAIL))
                })
                .unwrap()
                .unwrap();
            let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !job.is_finished() {
                assert!(std::time::Instant::now() < end);
                std::thread::yield_now();
            }
            s.running = Some(RunningBatch {
                task_ids: vec![first, second],
                cancel: cancel.clone(),
                job,
            });
            for task in &mut s.tasks {
                task.status = TaskStatus::Running;
            }
        }
        click(owner, st, HitPart::TaskPrompt(first));
        assert!(st.pin_ai_spatial.borrow().composer.is_none());
        click(owner, st, HitPart::TaskDelete(first));
        assert!(cancel.is_stopped());
        poll_application(app, true);
        let s = app.documents[0].state.pin_ai_spatial.borrow();
        assert!(s.running.is_none());
        assert_eq!(s.tasks.len(), 1);
        assert_eq!(s.tasks[0].id, second);
        assert_eq!(s.tasks[0].failure, Some(TaskFailure::Loom(Fault::Stopped)));
        assert_eq!(&*s.tasks[0].prompt, "second");
    });
}

#[test]
fn spatial_ai_hwnds_reject_review_without_erasing_failed_or_queued_siblings() {
    with_pin(|app, owner| unsafe {
        let st = &app.documents[0].state;
        let failed = submit(owner, st, "offline");
        click(owner, st, HitPart::Toggle(ToggleKind::BatchMode));
        let queued = submit(owner, st, "queued");
        let reviewed = submit(owner, st, "reviewed");
        st.pin_ai_spatial.borrow_mut().tasks[0].status = TaskStatus::Running;
        spatial::close_panel(st);
        let d = delivery(
            st,
            Ok(vec![GroupDelivery {
                task_items: vec![(reviewed, None, vec![])],
                cleanup: Default::default(),
                outcome: FlowOutcome::CanvasEdit { edited: image(90) },
            }]),
        );
        let revision = st.canvas.borrow().editor.revision();
        settle_delivery(app, owner, &[reviewed], d, true);
        let st = &app.documents[0].state;
        {
            let s = st.pin_ai_spatial.borrow();
            assert!(s.panel_open && IsWindowVisible(s.panel.as_ref().unwrap().hwnd()).as_bool());
            assert!(s.tasks[0].is_approved());
            assert_eq!(s.review.as_ref().unwrap().composite.pixels[0], 90);
        }
        click(owner, st, HitPart::TaskApprove(reviewed, false));
        assert_eq!(
            st.pin_ai_spatial
                .borrow()
                .review
                .as_ref()
                .unwrap()
                .composite
                .pixels[0],
            40
        );
        click(owner, st, HitPart::Primary);
        poll_application(app, true);
        let st = &app.documents[0].state;
        assert_eq!(st.canvas.borrow().editor.revision(), revision);
        let s = st.pin_ai_spatial.borrow();
        assert!(s.review.is_none());
        assert_eq!(s.tasks.len(), 2);
        assert_eq!(
            (s.tasks[0].id, s.tasks[0].status),
            (queued, TaskStatus::Queued)
        );
        assert_eq!(
            (s.tasks[1].id, s.tasks[1].status),
            (failed, TaskStatus::Failed)
        );
    });
}
