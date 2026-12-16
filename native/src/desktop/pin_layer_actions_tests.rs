//! Native transfer entry and paired history on an isolated, non-input
//! desktop. Exercise real visible HWNDs without sending physical input.
use super::*;
use crate::{
    desktop::{image::Image, workspace_window_fixture},
    pin_geometry::PinRect,
};
use otter_runtime::pin_layers::Edit;
use windows::Win32::Graphics::Gdi::ClientToScreen;

#[path = "pin_layer_feature_tests.rs"]
mod features;
#[path = "pin_layer_merge_tests.rs"]
mod merge_tests;

const BASE: [u8; 4] = [20, 40, 60, 255];
const TARGET: [u8; 4] = [82, 73, 15, 255];
const OBJECT: [u8; 4] = [12, 72, 196, 255];
const PATCH: (u32, u32) = (18, 12);
const OUT: POINT = POINT { x: 420, y: 256 };

struct Fixture(Application);
impl Drop for Fixture {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

fn pin(pixel: [u8; 4]) -> State {
    State::new(
        Some(Image {
            width: 96,
            height: 72,
            pixels: pixel.repeat(96 * 72).into(),
        }),
        true,
    )
    .unwrap()
}

unsafe fn fixture() -> Fixture {
    let instance = workspace_window_fixture::register();
    let frame = PinRect {
        x: 48,
        y: 64,
        width: 96,
        height: 72,
    };
    let first = DocumentWindow::create_at(instance, pin(BASE), frame).unwrap();
    let mut scene = Fixture(Application::new(instance, first));
    let app = &mut scene.0;
    let target = app
        .prepare_window_at(
            pin(TARGET),
            false,
            PinRect {
                x: 240,
                width: 192,
                height: 144,
                ..frame
            },
        )
        .unwrap();
    app.workspace
        .add_units([target.state.unit_id.clone()])
        .unwrap();
    app.documents.push(target);
    app.sync_capture_windows();
    for doc in &app.documents {
        doc.show_content(SW_SHOWNOACTIVATE);
        document(app, doc.window.0).unwrap();
    }
    let before = Frozen::capture(&app.documents[0]).unwrap();
    let stack = before
        .stack
        .adding(
            "Patch".into(),
            Plane {
                size: PATCH,
                offset: (11, 13),
                pixels: OBJECT.repeat((PATCH.0 * PATCH.1) as usize).into(),
            },
        )
        .unwrap();
    let plan = Prepared::compose(before.stamp, stack, || false).unwrap();
    apply(app, app.documents[0].window.0, plan).unwrap();
    assert_image(app, 0, 2, BASE, true);
    assert_image(app, 1, 1, TARGET, false);
    scene
}

unsafe fn assert_image(app: &Application, index: usize, count: usize, base: [u8; 4], patch: bool) {
    let doc = &app.documents[index];
    assert!(doc.is_alive() && IsWindowVisible(doc.window.0).as_bool());
    assert!(app.workspace.contains(&doc.state.unit_id));
    let snapshot = Frozen::capture(doc).unwrap();
    assert_eq!(snapshot.stack.layers.len(), count);
    assert_eq!(snapshot.stack.compose(|| false).unwrap(), snapshot.preview);
    let canvas = doc.state.canvas.borrow();
    let image = canvas.image.as_ref().unwrap();
    assert_eq!(image.pixels, snapshot.preview);
    let expected = if patch {
        (PATCH.0 * PATCH.1) as usize
    } else {
        0
    };
    assert_eq!(
        snapshot
            .preview
            .chunks_exact(4)
            .filter(|p| *p == OBJECT)
            .count(),
        expected
    );
    assert!(snapshot
        .preview
        .chunks_exact(4)
        .all(|p| p == base || p == OBJECT));
    if patch {
        let object = snapshot.stack.layers.last().unwrap();
        assert_eq!(object.size, PATCH);
        assert_eq!(&*object.pixels, &OBJECT.repeat(expected));
        let expected_origin = match index {
            0 => (11, 13),
            // At 2x zoom (119,49) lands on pixel (59,24), under the patch center.
            1 => (50, 18),
            _ => (0, 0),
        };
        assert_eq!(object.offset, expected_origin);
    }
}

unsafe fn over_target(app: &Application) -> POINT {
    let hwnd = app.documents[1].window.0;
    let mut p = POINT { x: 119, y: 49 };
    assert!(ClientToScreen(hwnd, &mut p).as_bool());
    assert_eq!(WindowFromPoint(p), hwnd);
    p
}

unsafe fn drop_patch(app: &mut Application, point: POINT, copy: bool) -> Result<()> {
    let source = &app.documents[0];
    let hwnd = source.window.0;
    let frozen = Frozen::capture(source)?;
    let layer = frozen.stack.selected;
    transfer::drop_layer(app, hwnd, frozen, point, copy, layer)
}

unsafe fn change_target(app: &Application, index: usize) {
    let target = &app.documents[index];
    let before = Frozen::capture(target).unwrap();
    let changed = before
        .stack
        .edited(Edit::Rename("Independent edit".into()))
        .unwrap();
    apply(
        app,
        target.window.0,
        Prepared::compose(before.stamp, changed, || false).unwrap(),
    )
    .unwrap();
}

unsafe fn reject_partial_undo(app: &mut Application, index: usize) {
    change_target(app, index);
    let source = Frozen::capture(&app.documents[0]).unwrap();
    let target = Frozen::capture(&app.documents[index]).unwrap();
    let h = app.documents[0].window.0;
    assert_eq!(history::step(app, h, false).unwrap_err().code(), E_ABORT);
    for (i, snap) in [(0, source), (index, target)] {
        let doc = &app.documents[i];
        assert!(doc.is_alive() && app.workspace.contains(&doc.state.unit_id));
        assert!(snap.stamp.matches(&doc.state.canvas.borrow().editor));
        assert_eq!(Frozen::capture(doc).unwrap().preview, snap.preview);
    }
}

#[test]
fn move_between_visible_pin_windows_undo_and_redo_both_sides_then_reject_conflict() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut scene = fixture();
        let app = &mut scene.0;
        let h = app.documents[0].window.0;
        let point = over_target(app);
        drop_patch(app, point, false).unwrap();
        assert_eq!(app.documents.len(), 2);
        assert_image(app, 0, 1, BASE, false);
        assert_image(app, 1, 2, TARGET, true);
        history::step(app, h, false).unwrap();
        assert_image(app, 0, 2, BASE, true);
        assert_image(app, 1, 1, TARGET, false);
        history::step(app, h, true).unwrap();
        assert_image(app, 0, 1, BASE, false);
        assert_image(app, 1, 2, TARGET, true);
        reject_partial_undo(app, 1);
    });
}

#[test]
fn panel_drop_out_creates_one_pin_and_undo_removes_its_window_and_workspace_owner() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut scene = fixture();
        let app = &mut scene.0;
        let h = app.documents[0].window.0;
        drop_patch(app, OUT, false).unwrap();
        assert_eq!(app.documents.len(), 3);
        assert_image(app, 0, 1, BASE, false);
        assert_image(app, 1, 1, TARGET, false);
        assert_image(app, 2, 1, OBJECT, true);
        let old = app.documents[2].window.0;
        let id = app.documents[2].state.unit_id.clone();
        history::step(app, h, false).unwrap();
        assert_eq!(app.documents.len(), 2);
        assert!(!IsWindow(Some(old)).as_bool());
        assert!(!app.workspace.contains(&id));
        assert_image(app, 0, 2, BASE, true);
        history::step(app, h, true).unwrap();
        assert_eq!(app.documents.len(), 3);
        assert_image(app, 0, 1, BASE, false);
        assert_image(app, 2, 1, OBJECT, true);
        reject_partial_undo(app, 2);
    });
}

#[test]
fn locked_drop_target_is_not_a_desktop_drop_and_copy_preserves_source_history() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut scene = fixture();
        let app = &mut scene.0;
        let point = over_target(app);
        let src = Frozen::capture(&app.documents[0]).unwrap();
        let dst = Frozen::capture(&app.documents[1]).unwrap();
        app.documents[1].state.pin_locked.set(true);
        assert!(drop_patch(app, point, false).is_err());
        assert_eq!(app.documents.len(), 2);
        assert!(src
            .stamp
            .matches(&app.documents[0].state.canvas.borrow().editor));
        assert!(dst
            .stamp
            .matches(&app.documents[1].state.canvas.borrow().editor));
        app.documents[1].state.pin_locked.set(false);
        drop_patch(app, point, true).unwrap();
        assert_eq!(app.documents.len(), 2);
        assert_image(app, 0, 2, BASE, true);
        assert_image(app, 1, 2, TARGET, true);
        let target = app.documents[1].window.0;
        history::step(app, target, false).unwrap();
        assert_image(app, 1, 1, TARGET, false);
        assert!(src
            .stamp
            .matches(&app.documents[0].state.canvas.borrow().editor));
    });
}

#[test]
fn split_candidate_adopts_once_then_visible_input_excludes_hidden_and_covered_pixels() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let scene = fixture();
        let app = &scene.0;
        let doc = &app.documents[0];
        let hwnd = doc.window.0;
        let before = Frozen::capture(doc).unwrap();
        let block = |x: usize, color: [u8; 4]| {
            let mut plane = vec![0; 96 * 72 * 4];
            for y in 27..45 {
                for col in x..x + 16 {
                    let at = (y * 96 + col) * 4;
                    plane[at..at + 4].copy_from_slice(&color);
                }
            }
            Pixels::from(plane)
        };
        let candidate = Candidate {
            size: (96, 72),
            kind: Kind::Layers,
            images: vec![
                BASE.repeat(96 * 72).into(),
                block(28, OBJECT),
                block(60, TARGET),
            ],
            new_pin: false,
        };
        let stack = candidate_stack(candidate).unwrap();
        assert_eq!(stack.layers[1].offset, (28, 27));
        assert_eq!(stack.layers[2].offset, (60, 27));
        let plan = Prepared::compose(before.stamp.clone(), stack, || false).unwrap();
        assert!(before.stamp.matches(&doc.state.canvas.borrow().editor));
        apply(app, hwnd, plan).unwrap();
        assert_eq!(Frozen::capture(doc).unwrap().stack.layers.len(), 3);
        assert!(crate::desktop::pin_settings_history::step(hwnd, &doc.state, false).unwrap());
        assert_image(app, 0, 2, BASE, true);
        assert!(crate::desktop::pin_settings_history::step(hwnd, &doc.state, true).unwrap());
        let adopted = Frozen::capture(doc).unwrap();
        let edited = adopted
            .stack
            .edited(Edit::ToggleVisible)
            .unwrap()
            .adding(
                "Cover".into(),
                Plane {
                    size: (16, 18),
                    offset: (28, 27),
                    pixels: BASE.repeat(16 * 18).into(),
                },
            )
            .unwrap();
        apply(
            app,
            hwnd,
            Prepared::compose(adopted.stamp, edited, || false).unwrap(),
        )
        .unwrap();
        // The local editable session still has both markers; the same display
        // snapshot supplied for AI/reference selection must have neither.
        let (source, proof) = Source::capture_display(&doc.state).unwrap();
        let flat = source.compose(&Default::default()).unwrap();
        assert!(proof.current(&doc.state));
        assert_eq!((flat.width, flat.height), (96, 72));
        assert!(!flat
            .pixels
            .chunks_exact(4)
            .any(|p| p == TARGET || p == OBJECT));
        for x in [36, 68] {
            let start = (36 * 96 + x) * 4;
            assert_eq!(&flat.pixels[start..start + 4], BASE);
        }
        let canvas = doc.state.canvas.borrow();
        assert!(canvas.editor.export_snapshot().pin_layers().is_none());
        assert_eq!(
            canvas
                .editor
                .session_snapshot()
                .pin_layers()
                .unwrap()
                .layers
                .len(),
            4
        );
    });
}

#[test]
fn document_edit_does_not_apply_window_opacity_twice_and_free_edit_tracks_new_canvas() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut scene = fixture();
        let app = &mut scene.0;
        let doc = &app.documents[0];
        let hwnd = doc.window.0;
        doc.state.canvas.borrow_mut().normal_opacity = 0.5;
        let display = || {
            Source::capture_display(&doc.state)
                .unwrap()
                .0
                .compose(&Default::default())
                .unwrap()
        };
        let before = display();
        let editing = Source::capture_document(&doc.state)
            .unwrap()
            .0
            .compose(&Default::default())
            .unwrap();
        assert_eq!(&editing.pixels[..4], BASE);
        assert!((127..=128).contains(&before.pixels[3]));
        let mut masked = editing.pixels.to_vec();
        masked[..4].copy_from_slice(&TARGET);
        let adopt = |kind, size, pixels| {
            let stack = candidate_stack(Candidate {
                kind,
                size,
                images: vec![pixels],
                new_pin: false,
            })
            .unwrap();
            let stamp = doc.state.canvas.borrow().editor.document_stamp();
            apply(
                app,
                hwnd,
                Prepared::compose(stamp, stack, || false).unwrap(),
            )
            .unwrap();
        };
        adopt(Kind::Mask, (96, 72), Pixels::from(masked));
        let after = display();
        assert_ne!(&after.pixels[..4], &before.pixels[..4]);
        assert_eq!(&after.pixels[4..], &before.pixels[4..]);
        let original = crate::desktop::pin_settings_history::frame(hwnd).unwrap();
        adopt(Kind::Edit, (128, 96), TARGET.repeat(128 * 96).into());
        let expanded = crate::desktop::pin_settings_history::frame(hwnd).unwrap();
        assert!(expanded.width > original.width && expanded.height > original.height);
        history::step(app, hwnd, false).unwrap();
        assert_eq!(
            crate::desktop::pin_settings_history::frame(hwnd).unwrap(),
            original
        );
    });
}

#[test]
fn detached_window_keeps_original_plane_and_applies_layer_opacity_once() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut scene = fixture();
        let app = &mut scene.0;
        let doc = &app.documents[0];
        let before = Frozen::capture(doc).unwrap();
        let faded = before.stack.edited(Edit::Opacity(128)).unwrap();
        apply(
            app,
            doc.window.0,
            Prepared::compose(before.stamp, faded, || false).unwrap(),
        )
        .unwrap();
        drop_patch(app, OUT, false).unwrap();
        let dest = &app.documents[2];
        let snap = Frozen::capture(dest).unwrap();
        assert_eq!(snap.stack.layers[0].opacity, 128);
        assert_eq!(&snap.stack.layers[0].pixels[..4], OBJECT);
        assert_eq!(&snap.preview[..4], &[6, 36, 98, 128]);
        assert_eq!(
            dest.state.canvas.borrow().image.as_ref().unwrap().pixels,
            snap.preview
        );
    });
}

#[test]
fn closing_target_after_transfer_preserves_source_and_blocks_one_sided_undo() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut scene = fixture();
        let app = &mut scene.0;
        let point = over_target(app);
        drop_patch(app, point, false).unwrap();
        let h = app.documents[0].window.0;
        let moved = Frozen::capture(&app.documents[0]).unwrap();
        let other = app.documents.pop().unwrap();
        assert_eq!(other.window.0, WindowFromPoint(point));
        drop(other);
        app.retain_workspace_owners();
        app.sync_capture_windows();
        assert_eq!(history::step(app, h, false).unwrap_err().code(), E_ABORT);
        assert!(moved
            .stamp
            .matches(&app.documents[0].state.canvas.borrow().editor));
        assert_image(app, 0, 1, BASE, false);
    });
}
