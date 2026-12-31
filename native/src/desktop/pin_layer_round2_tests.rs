//! Real WIC pixels, workspace-owned windows and COM callbacks on an isolated desktop.
use super::*;
use crate::{
    desktop::{drag_transport, file_drop},
    editor::scene_tree::DropZone,
};
use windows::Win32::Foundation::POINTL;
use windows::Win32::System::{Ole::DROPEFFECT_COPY, SystemServices::MK_SHIFT};

fn pixel(s: &State, x: usize, y: usize) -> [u8; 4] {
    let (source, evidence) = Source::capture_document(s).unwrap();
    let im = source.compose(&Default::default()).unwrap();
    assert!(evidence.current(s));
    let i = (y * im.width as usize + x) * 4;
    im.pixels[i..i + 4].try_into().unwrap()
}

#[test]
fn lower_raster_covers_child_stroke_and_three_zones_flip_export_pixels() {
    with_pins(|app, a, _| unsafe {
        let s = &app.documents[0].state;
        {
            let mut c = s.canvas.borrow_mut();
            c.editor.select_scene_node(Node::Layer(1));
            c.editor
                .begin(Tool::Rectangle, Point { x: 13., y: 16. })
                .unwrap();
            c.editor.extend(Point { x: 26., y: 22. }).unwrap();
            assert!(c.editor.commit());
        }
        let covered = pixel(s, 18, 16);
        assert_eq!(covered, OBJECT);
        let stamp = s.canvas.borrow().editor.document_stamp();
        preview::reorder(a, s, &Node::Layer(2), &Node::Layer(1), DropZone::Before).unwrap();
        assert_eq!(pixel(s, 18, 16), OBJECT);
        assert!(stamp.matches(&s.canvas.borrow().editor));
        preview::cancel(a);
        for (zone, cover) in [
            (DropZone::Before, false),
            (DropZone::Inside, true),
            (DropZone::After, true),
        ] {
            execute_tree_command(
                app,
                a,
                actions::DeferredLayerCommand::MoveScene(Node::Layer(2), Node::Layer(1), zone),
            )
            .unwrap();
            let s = &app.documents[0].state;
            let painted = pixel(s, 18, 16);
            assert_eq!(painted == OBJECT, cover, "{zone:?}: {painted:?}");
            assert_ne!(painted, BASE);
            if zone == DropZone::Before {
                assert!(s.canvas.borrow_mut().editor.undo());
                assert_eq!(pixel(s, 18, 16), OBJECT);
                assert!(s.canvas.borrow_mut().editor.redo());
                assert_eq!(pixel(s, 18, 16), painted);
            }
        }
    })
}

#[test]
fn preview_cross_pin_link_color_move_leave_and_no_document_writes() {
    with_pins(|app, a, _| unsafe {
        let pt = over_target(app);
        let target = &app.documents[1].state;
        let stamp = target.canvas.borrow().editor.document_stamp();
        for link in [false, true] {
            preview::request(a, pt, (!link).then_some(vec![Node::Layer(2)]));
            preview::flush(app);
            {
                let c = target.canvas.borrow();
                let scene = c.layer_preview.as_ref().unwrap();
                let added = &scene.editor.pin_layers().unwrap().layers[1];
                assert_eq!(added.opacity, 166);
                assert_eq!(added.offset, if link { (11, -12) } else { (50, 18) });
                assert_eq!(scene.color, if link { 0x38bdf8 } else { 0x19ccff });
                assert!(stamp.matches(&c.editor));
            }
            assert_eq!(pixel(target, 59, 24), TARGET);
            preview::request(a, POINT { x: -1, y: -1 }, None);
            preview::flush(app);
            assert!(target.canvas.borrow().layer_preview.is_none());
            preview::cancel(a);
        }
        assert!(!target.canvas.borrow_mut().editor.undo());
    })
}

#[test]
fn unlink_restores_latest_unlocked_nested_vectors_and_detaches_patch() {
    with_pins(|app, a, b| unsafe {
        link_pin_into_target_pin(app, a, b, None).unwrap();
        let child = annotate(&app.documents[0].state);
        app.documents[0]
            .state
            .canvas
            .borrow_mut()
            .editor
            .toggle_scene_node_locked(&child)
            .unwrap();
        app.process_layer_history();
        for edit in [Edit::Move(5, 7), Edit::Opacity(128)] {
            execute_tree_command(
                app,
                b,
                actions::DeferredLayerCommand::LayerEdit { layer_id: 2, edit },
            )
            .unwrap();
        }
        unlink_for_pin_or_layers(app, b, Some(vec![2])).unwrap();
        let patch = {
            let s = &app.documents[1].state;
            let mut c = s.canvas.borrow_mut();
            let e = &mut c.editor;
            let l = &e.pin_layers().unwrap().layers[2];
            assert_eq!((l.offset, l.opacity, l.locked), ((16, 20), 128, false));
            let patch = Node::Layer(l.id);
            let rows = e.flatten_scene_rows("root", "base");
            let vector = rows.last().unwrap();
            assert_eq!(vector.parent.as_ref(), Some(&patch));
            assert_ne!(vector.id, child);
            assert!(!vector.effective_locked);
            assert_eq!(e.elements()[0].points[0], Point { x: 17., y: 22. });
            assert!((e.elements()[0].opacity - 128. / 255.).abs() < 0.001);
            e.select_scene_node(patch.clone());
            assert!(e.can_extract_scene(std::slice::from_ref(&patch)));
            patch
        };
        payload::extract(app, b, &[patch], true).unwrap();
        assert_eq!(app.documents.len(), 3);
        assert!(app.documents[1]
            .state
            .canvas
            .borrow()
            .editor
            .elements()
            .is_empty());
        assert_eq!(
            app.documents[2]
                .state
                .canvas
                .borrow()
                .editor
                .elements()
                .len(),
            1
        );
    })
}

#[test]
fn ole_internal_drag_uses_memory_and_consumes_only_on_drop() {
    with_pins(|app, _, b| unsafe {
        let source = &app.documents[0].state;
        let dest = &app.documents[1].state;
        let file = std::path::PathBuf::from(r"C:\otter-memory-only-does-not-exist.png");
        let ticket = file_drop::OleSource::begin(source.unit_id.clone(), file.clone());
        ticket.capture(source);
        let data = drag_transport::data::prepare(&[file]).unwrap();
        let target = file_drop::target::make(b, b);
        let p = over_target(app);
        let pt = POINTL { x: p.x, y: p.y };
        let mut effect = DROPEFFECT_COPY;
        target
            .DragEnter(&data.object, MK_SHIFT, pt, &mut effect)
            .unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);
        assert!(dest.canvas.borrow().layer_preview.is_some());
        target.DragLeave().unwrap();
        assert!(dest.canvas.borrow().layer_preview.is_none());
        target
            .DragEnter(&data.object, MK_SHIFT, pt, &mut effect)
            .unwrap();
        target.DragOver(MK_SHIFT, pt, &mut effect).unwrap();
        target
            .Drop(&data.object, MK_SHIFT, pt, &mut effect)
            .unwrap();
        assert_eq!(effect, DROPEFFECT_COPY);
        assert!(dest.canvas.borrow().layer_preview.is_none());
        assert!(!dest.canvas.borrow_mut().editor.undo());
        app.process_layer_history();
        assert_eq!(
            app.documents[1]
                .state
                .canvas
                .borrow()
                .editor
                .pin_layers()
                .unwrap()
                .layers
                .len(),
            3
        );
    })
}

#[test]
fn ole_external_drag_over_reuses_decoded_pixels_then_leaves_or_imports_once() {
    with_pins(|app, _, b| unsafe {
        let file =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/branding/32x32.png");
        let data = drag_transport::data::prepare(&[file]).unwrap();
        let target = file_drop::target::make(b, b);
        let p = over_target(app);
        let pt = POINTL { x: p.x, y: p.y };
        let mut effect = DROPEFFECT_COPY;
        let mut committed = None;
        for commit in [false, true] {
            let s = &app.documents[1].state;
            target
                .DragEnter(&data.object, MK_SHIFT, pt, &mut effect)
                .unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while s.canvas.borrow().layer_preview.is_none() {
                assert!(std::time::Instant::now() < deadline);
                target.DragOver(MK_SHIFT, pt, &mut effect).unwrap();
                std::thread::yield_now();
            }
            let image = || {
                s.canvas
                    .borrow()
                    .layer_preview
                    .as_ref()
                    .unwrap()
                    .editor
                    .pin_layers()
                    .unwrap()
                    .layers[1]
                    .clone()
            };
            let first = image();
            assert_eq!((first.offset, first.opacity), ((43, 8), 166));
            target
                .DragOver(MK_SHIFT, POINTL { x: p.x + 4, y: p.y }, &mut effect)
                .unwrap();
            assert_eq!(image().offset, (45, 8));
            assert!(first.pixels.same_storage(&image().pixels));
            assert!(!s.canvas.borrow_mut().editor.undo());
            if commit {
                committed = Some(first.pixels);
                target
                    .Drop(&data.object, MK_SHIFT, pt, &mut effect)
                    .unwrap();
            } else {
                target.DragLeave().unwrap();
            }
            assert!(s.canvas.borrow().layer_preview.is_none());
            assert_eq!(s.pin_settings.borrow().pending_layer_cmd.is_some(), commit);
        }
        app.process_layer_history();
        let mut c = app.documents[1].state.canvas.borrow_mut();
        let layers = &c.editor.pin_layers().unwrap().layers;
        assert_eq!(layers.len(), 2);
        assert!(committed.unwrap().same_storage(&layers[1].pixels));
        assert_eq!(layers[1].offset, (43, 8));
        assert!(c.editor.undo());
        assert!(c.editor.pin_layers().is_none());
    })
}
