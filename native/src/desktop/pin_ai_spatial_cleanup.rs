//! Bind approval, pixels and consumable IDs to one immutable display revision.
use crate::{
    ai_flow_contract::BatchTaskSpec,
    ai_flow_scene::{FlowCleanup, SceneManifest},
    desktop::{
        application::{pin_layer_actions, Application},
        image::Image,
        pin_ai_spatial::{
            self,
            model::{AiTask, InPlaceReview, TaskFailure, TaskRegionOutput, TaskStatus},
        },
        pin_palette_source::Evidence,
        State,
    },
    editor::DocumentStamp,
    loom_image_task::{Candidate, Kind},
};
use windows::Win32::{Foundation::HWND, Graphics::Gdi::InvalidateRect};

pub(super) fn review_region(region: Option<[u32; 4]>, cleanup: &FlowCleanup) -> Option<[u32; 4]> {
    region.filter(|_| cleanup.region_clipped)
}

// Smart merging is safe for disjoint closed masks. Unbounded outputs must
// have separate review images; copying one joint image into both leaks rejects.
pub(super) fn separable(tasks: &[BatchTaskSpec], scene: &SceneManifest, size: (u32, u32)) -> bool {
    let mut boxes: Vec<[u32; 4]> = Vec::new();
    for t in tasks {
        let Some([x, y, w, h]) = t.region else {
            return false;
        };
        if !scene
            .with_targeted_ids(&t.targeted_annotation_ids)
            .targeted_are_pure_closed_roi()
        {
            return false;
        }
        let l = x.saturating_sub(18);
        let top = y.saturating_sub(18);
        let r = (x + w + 18).min(size.0);
        let b = (y + h + 18).min(size.1);
        if boxes
            .iter()
            .any(|&[a, c, d, e]| l < d && a < r && top < e && c < b)
        {
            return false;
        }
        boxes.push([l, top, r, b]);
    }
    true
}

pub(super) fn outputs(
    items: Vec<(u64, Option<[u32; 4]>, Vec<String>)>,
    image: Image,
    cleanup: FlowCleanup,
) -> Vec<TaskRegionOutput> {
    let shared = items.len() > 1;
    items
        .into_iter()
        .map(|(task_id, region, ids)| {
            let mut cleanup = cleanup.clone();
            if shared {
                cleanup.consume_annotation_ids.retain(|id| ids.contains(id));
            }
            TaskRegionOutput {
                task_id,
                targeted_annotation_ids: ids,
                region,
                image: image.clone(),
                cleanup,
            }
        })
        .collect()
}

fn approved_cleanup(outputs: &[TaskRegionOutput], tasks: &[AiTask]) -> Option<FlowCleanup> {
    let mut result: Option<FlowCleanup> = None;
    // Explicit rejection overrides even an approved planner's attempt to
    // consume the other task's visible, otherwise valid target ID.
    let mut protected = std::collections::HashSet::new();
    for output in outputs {
        if !tasks
            .iter()
            .any(|t| t.id == output.task_id && t.is_approved())
        {
            protected.extend(output.targeted_annotation_ids.iter());
            continue;
        }
        let cleanup = result.get_or_insert_with(|| FlowCleanup {
            region_clipped: true,
            ..Default::default()
        });
        cleanup.region_clipped &= output.cleanup.region_clipped;
        cleanup.consume_translation_overlay |= output.cleanup.consume_translation_overlay;
        for id in &output.cleanup.consume_annotation_ids {
            if !cleanup.consume_annotation_ids.contains(id) {
                cleanup.consume_annotation_ids.push(id.clone());
            }
        }
    }
    if let Some(cleanup) = &mut result {
        cleanup
            .consume_annotation_ids
            .retain(|id| !protected.contains(id));
    }
    result
}

pub(super) unsafe fn mount(
    app: &mut Application,
    hwnd: HWND,
    stamp: DocumentStamp,
    candidate: Candidate,
    cleanup: &FlowCleanup,
    visible: bool,
) -> TaskStatus {
    let result = if candidate.new_pin {
        app.spawn_spatial_ai_expanded_nodes(hwnd, stamp, candidate, visible)
    } else {
        pin_layer_actions::commit_spatial_in_place_with_cleanup(
            app, hwnd, stamp, candidate, cleanup,
        )
    };
    if result.is_ok() {
        TaskStatus::DoneExpanded
    } else {
        TaskStatus::Failed
    }
}

pub(super) unsafe fn present(
    hwnd: HWND,
    state: &State,
    stamp: DocumentStamp,
    evidence: Evidence,
    clean: Image,
    guide: Option<Image>,
    items: Vec<TaskRegionOutput>,
) {
    let mut s = state.pin_ai_spatial.borrow_mut();
    let mut outputs = Vec::new();
    if let Some(old) = s.review.take() {
        if old.evidence.current(state) {
            outputs = old.outputs;
        } else {
            for t in &mut s.tasks {
                if t.is_review() {
                    t.fail(TaskFailure::Source);
                }
            }
        }
    }
    let first = s
        .tasks
        .iter()
        .position(|t| items.iter().any(|item| item.task_id == t.id));
    for item in items {
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == item.task_id) {
            t.status = TaskStatus::Review { approved: true };
            t.failure = None;
            outputs.retain(|o| o.task_id != item.task_id);
            outputs.push(item);
        }
    }
    let current = evidence.current(state);
    if current {
        s.review = InPlaceReview::new(
            guide.unwrap_or_else(|| clean.clone()),
            clean,
            stamp,
            evidence,
            outputs,
            &s.tasks,
        );
    }
    s.panel_open = true;
    if let Some(i) = first {
        s.reveal(i);
    }
    if s.review.is_none() {
        for t in &mut s.tasks {
            if t.is_review() {
                t.fail(if current {
                    TaskFailure::Apply
                } else {
                    TaskFailure::Source
                });
            }
        }
        let ab = s.ab_overlay.clone();
        drop(s);
        if let Some(ab) = ab {
            ab.hide();
        }
        let _ = pin_ai_spatial::open_panel(hwnd, state);
    } else {
        drop(s);
        pin_ai_spatial::present_in_place_review(hwnd, state);
    }
}

pub(super) unsafe fn execute_apply_all(app: &mut Application, hwnd: HWND) {
    let Some(doc) = app
        .documents
        .iter()
        .find(|d| d.window.0 == hwnd && d.is_alive())
    else {
        return;
    };
    let (payload, ab) = {
        let mut s = doc.state.pin_ai_spatial.borrow_mut();
        let Some(mut review) = s.review.take() else {
            return;
        };
        let payload = approved_cleanup(&review.outputs, &s.tasks).map(|cleanup| {
            if !review.evidence.current(&doc.state) || !review.refresh_composite(&s.tasks) {
                return None;
            }
            let image = review.composite;
            let candidate = Candidate {
                size: (image.width, image.height),
                kind: Kind::Edit,
                images: vec![image.pixels],
                new_pin: false,
            };
            Some((review.stamp, candidate, cleanup))
        });
        (payload, s.ab_overlay.clone())
    };
    if let Some(ab) = ab {
        ab.hide();
    }
    let committed = match payload {
        None => true, // All rejected: dismiss only, no document or translation writes.
        Some(None) => false,
        Some(Some((stamp, candidate, cleanup))) => {
            pin_layer_actions::commit_spatial_in_place_with_cleanup(
                app, hwnd, stamp, candidate, &cleanup,
            )
            .is_ok()
        }
    };
    if let Some(doc) = app
        .documents
        .iter()
        .find(|d| d.window.0 == hwnd && d.is_alive())
    {
        let mut s = doc.state.pin_ai_spatial.borrow_mut();
        if committed {
            // Applying (or rejecting) a review must not discard unrelated
            // errors, pending sends, active workers or an unfinished draft.
            s.tasks.retain(|t| !t.is_review());
            s.scroll_index = 0;
        } else {
            for t in &mut s.tasks {
                if t.is_review() {
                    t.fail(TaskFailure::Apply);
                }
            }
        }
        drop(s);
        pin_ai_spatial::refresh_ui(hwnd, &doc.state);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests {
    use super::super::capture::{self, Frame};
    use super::*;
    use crate::{
        ai_flow_contract::PresetFlow,
        desktop::{
            pin_ai_spatial::model::{compose_approved_image, AiTarget},
            pin_palette_source::Source,
            translation_inline_edit_preserves_ocr_digest_and_persists_tests as fixture,
            translation_layer, workspace_window_fixture, Apartment,
        },
        editor::{Editor, Tool},
        viewport::Point,
    };
    use std::sync::atomic::AtomicBool;

    fn task(id: u64, approved: bool) -> AiTask {
        AiTask {
            id,
            target: AiTarget::WholePin,
            prompt: Default::default(),
            preset: PresetFlow::None,
            references: vec![],
            status: TaskStatus::Review { approved },
            failure: None,
        }
    }
    fn image(c: u8) -> Image {
        Image {
            width: 80,
            height: 1,
            pixels: [c, 0, 0, 255].repeat(80).into(),
        }
    }

    #[test]
    fn per_task_approval_partitions_shared_ids_and_all_rejected_is_no_commit() {
        let mut tasks = [task(1, true), task(2, false)];
        let cleanup = FlowCleanup {
            consume_annotation_ids: vec!["ann_1".into(), "ann_2".into()],
            region_clipped: true,
            ..Default::default()
        };
        let mut out = outputs(
            vec![
                (1, Some([4, 0, 4, 1]), vec!["ann_1".into()]),
                (2, Some([70, 0, 4, 1]), vec!["ann_2".into()]),
            ],
            image(8),
            cleanup,
        );
        assert_eq!(out[0].cleanup.consume_annotation_ids, ["ann_1"]);
        out[0].cleanup.consume_annotation_ids.push("ann_2".into());
        out[1].cleanup.consume_translation_overlay = true;
        let approved = approved_cleanup(&out, &tasks).unwrap();
        assert_eq!(approved.consume_annotation_ids, ["ann_1"]);
        assert!(!approved.consume_translation_overlay);
        tasks[0].status = TaskStatus::Review { approved: false };
        assert_eq!(approved_cleanup(&out, &tasks), None);
        tasks[1].status = TaskStatus::Review { approved: true };
        let second = approved_cleanup(&out, &tasks).unwrap();
        assert_eq!(second.consume_annotation_ids, ["ann_2"]);
        assert!(second.consume_translation_overlay);
    }

    #[test]
    fn ai_flow_unmasked_pointer_survives_review_outside_stroke_box() {
        let cleanup = FlowCleanup::default();
        let region = review_region(Some([1, 0, 2, 1]), &cleanup);
        assert!(region.is_none());
        let out = outputs(vec![(1, region, vec![])], image(9), cleanup);
        let result = compose_approved_image(&image(1), &out, &[task(1, true)]).unwrap();
        assert_eq!(result.pixels[79 * 4], 9);
    }

    #[test]
    fn ai_flow_separate_unmasked_edits_preserve_each_approved_delta() {
        let mut a = image(1);
        let mut b = image(1);
        a.pixels.as_mut_unique().unwrap()[0] = 8;
        b.pixels.as_mut_unique().unwrap()[316] = 9;
        let mut out = outputs(vec![(1, None, vec![])], a, FlowCleanup::default());
        out.extend(outputs(vec![(2, None, vec![])], b, FlowCleanup::default()));
        for (first, expected) in [(true, 8), (false, 1)] {
            let result =
                compose_approved_image(&image(1), &out, &[task(1, first), task(2, true)]).unwrap();
            assert_eq!((result.pixels[0], result.pixels[316]), (expected, 9));
        }
    }

    #[test]
    fn ai_flow_wic_bakes_solid_redaction_in_both_planes() {
        use crate::stroke_style::{Color, StrokeStyle};
        let _apt = Apartment::new().unwrap();
        let base = Image {
            width: 64,
            height: 64,
            pixels: [255, 255, 255, 255].repeat(4096).into(),
        };
        let state = State::new(Some(base), true).unwrap();
        {
            let mut c = state.canvas.borrow_mut();
            c.editor.set_style(
                StrokeStyle::new(16., Color(0, 0, 0))
                    .unwrap()
                    .with_solid_mask(Some(Color(0, 0, 0))),
            );
            c.editor
                .begin(Tool::Mosaic, Point { x: 8., y: 18. })
                .unwrap();
            c.editor.extend(Point { x: 55., y: 18. }).unwrap();
            assert!(c.editor.commit());
        }
        let stop = AtomicBool::new(false);
        let (source, _) = Source::capture_document(&state).unwrap();
        assert!(!source.has_non_redaction_overlays());
        let (only, none) = source.compose_dual(&stop).unwrap();
        assert!(none.is_none());
        let i = (18 * 64 + 32) * 4;
        assert_eq!(&only.pixels[i..i + 4], &[0, 0, 0, 255]);
        {
            let mut c = state.canvas.borrow_mut();
            c.editor.begin(Tool::Line, Point { x: 8., y: 45. }).unwrap();
            c.editor.extend(Point { x: 55., y: 45. }).unwrap();
            assert!(c.editor.commit());
        }
        let (source, _) = Source::capture_document(&state).unwrap();
        let (clean, guide) = source.compose_dual(&stop).unwrap();
        let guide = guide.unwrap();
        assert_eq!(clean.pixels, only.pixels);
        assert_ne!(clean.pixels, guide.pixels);
        assert_eq!(&guide.pixels[i..i + 4], &[0, 0, 0, 255]);
        let scene = capture::capture(&state, Frame(source.bounds));
        assert_eq!(scene.baked_redaction_count, 1);
        assert_eq!(scene.controls.len(), 1);
        assert_eq!(scene.controls[0].tool, "line");
    }

    #[test]
    fn ai_flow_manifest_filters_redactions_hidden_nodes_and_maps_crop() {
        let mut editor = Editor::default();
        for tool in [Tool::Mosaic, Tool::Arrow, Tool::Rectangle] {
            editor.begin(tool, Point { x: 12., y: 18. }).unwrap();
            editor.extend(Point { x: 22., y: 24. }).unwrap();
            assert!(editor.commit());
        }
        let hidden = crate::editor::scene_tree::SceneNodeId::Annotation(
            editor.elements()[2].annotation_id().into(),
        );
        editor.toggle_scene_node_visible(&hidden).unwrap();
        let (scene, _) = capture::vectors(&editor, Frame([10., 15., 20., 20.]));
        assert_eq!(scene.baked_redaction_count, 1);
        assert_eq!(scene.controls.len(), 1);
        assert_eq!(scene.controls[0].endpoints, Some([[2, 3], [12, 9]]));
        assert!(!serde_json::to_string(&scene)
            .unwrap()
            .contains(editor.elements()[0].annotation_id()));
    }

    #[test]
    fn ai_flow_live_translation_override_dual_capture_and_rejection_keep_original() {
        workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let _apt = Apartment::new().unwrap();
            let doc = fixture::pin(true, false);
            let hwnd = doc.window.0;
            let mut app = Application::new(workspace_window_fixture::register(), doc);
            let state = &app.documents[0].state;
            translation_layer::change(hwnd, state, |table, blocks| {
                table.change(&blocks.key, 0, Some(fixture::AFTER.into()))
            })
            .unwrap();
            let (src, evidence) = Source::capture_document(state).unwrap();
            let scene = capture::capture(state, Frame(src.bounds));
            let translation = scene.translation.unwrap();
            let block = &translation.blocks[0];
            assert_eq!(block.source_text, "Worker pool");
            assert_eq!(block.translated_text, fixture::AFTER);
            assert_eq!(block.rect, [30, 44, 165, 46]);
            let (clean, guide) = src.compose_dual(&AtomicBool::new(false)).unwrap();
            let before = guide.unwrap();
            assert_ne!(before.pixels, clean.pixels);
            assert_eq!(
                clean.pixels,
                state.canvas.borrow().image.as_ref().unwrap().pixels
            );
            let stamp = state.canvas.borrow().editor.document_stamp();
            let mut s = state.pin_ai_spatial.borrow_mut();
            s.tasks = vec![task(1, false)];
            let cleanup = FlowCleanup {
                consume_translation_overlay: true,
                consume_annotation_ids: vec![scene.controls[0].annotation_id.clone()],
                region_clipped: false,
            };
            let out = outputs(vec![(1, None, vec![])], image(7), cleanup);
            s.review = InPlaceReview::new(before, clean, stamp.clone(), evidence, out, &s.tasks);
            assert!(s.review.is_some());
            drop(s);
            execute_apply_all(&mut app, hwnd);
            let state = &app.documents[0].state;
            assert!(state.pin_ai_spatial.borrow().tasks.is_empty());
            let c = state.canvas.borrow();
            assert!(stamp.matches(&c.editor));
            assert_eq!(c.editor.elements().len(), 1);
            assert!(translation_layer::visible(&c, None).is_some());
        });
    }
}
