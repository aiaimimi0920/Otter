//! A real child EDIT commits into the companion table; the standard workspace restore consumes the saved field.
use super::*;
use crate::{crop_geometry::Rect, extension_visual as visual, viewport::Point};
use serde_json::json;
use std::sync::{atomic::AtomicBool, Arc};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::UI::HiDpi::GetDpiForWindow,
};

pub(super) const BEFORE: &str = "工人池";
pub(super) const AFTER: &str = "工作线程池";
pub(super) const SIZE: (u32, u32) = (240, 120);

pub(super) fn base() -> image::Image {
    let pixels = (0..SIZE.1)
        .flat_map(|y| {
            (0..SIZE.0).flat_map(move |x| {
                if (35..43).contains(&x) && (58..74).contains(&y) {
                    [237, 237, 237, 255]
                } else {
                    [60 + (x / 8) as u8, 36 + (x / 16) as u8, 23, 255]
                }
            })
        })
        .collect::<Vec<_>>();
    image::Image {
        width: SIZE.0,
        height: SIZE.1,
        pixels: pixels.into(),
    }
}

fn store() -> crate::unit_attachment_store::Store {
    let mut ocr = crate::unit_attachment_store::tests::attachment();
    ocr["payload"] = json!({"fullText":"Worker pool","sourceWidth":SIZE.0,"sourceHeight":SIZE.1,
        "textBlocks":[{"left":30,"top":44,"width":165,"height":46,"text":"Worker pool"}],
        "visible":false,"surfaceScene":{"id":"ocr","type":"text","props":{"text":"Worker pool"}}});
    let digest = crate::unit_attachment_json::digest(&ocr["payload"]);
    ocr["payloadDigest"] = json!(digest);
    let translation = json!({"attachmentId":"neuro.official/text-translation.result",
        "typeId":visual::TRANSLATION,"schemaVersion":"1","revision":1,"pluginId":visual::TRANSLATE,
        "pluginVersion":"1.0.0","resourceRefs":[],"overlayVisible":true,
        "payload":{"sourceRevision":0,"sourceAttachment":{"attachmentId":"neuro.official/ocr.result",
            "revision":1,"digest":digest},"originalText":"Worker pool","visible":true,
            "textBlocks":[{"sourceBlockIndices":[0],"translatedText":BEFORE}],
            "surfaceScene":{"id":"result","type":"text","props":{"text":BEFORE}}}});
    crate::unit_attachment_store::tests::store(vec![ocr, translation])
}

pub(super) unsafe fn pin(arrow: bool, spot: bool) -> document_window::DocumentWindow {
    let instance = workspace_window_fixture::register();
    let state = State::new(Some(base()), true).unwrap();
    if arrow {
        let mut c = state.canvas.borrow_mut();
        c.editor.set_style(
            crate::stroke_style::StrokeStyle::default()
                .with_color(crate::stroke_style::Color(255, 0, 0)),
        );
        c.editor
            .begin(crate::editor::Tool::Arrow, Point { x: 25., y: 58. })
            .unwrap();
        c.editor.extend(Point { x: 220., y: 58. }).unwrap();
        assert!(c.editor.commit());
    }
    if spot {
        translation_peek_and_wysiwyg_export_tests::spotlight(&mut state.canvas.borrow_mut().editor);
    }
    state.extensions.borrow_mut().snapshot = Some(Arc::new(visual::tests::catalog()));
    *state.extension_document.borrow_mut() = extension_document::Owner::restore(store(), None);
    let doc = document_window::DocumentWindow::create(instance, state, false).unwrap();
    extension_overlay::sync(doc.window.0, &doc.state).unwrap();
    {
        let mut c = doc.state.canvas.borrow_mut();
        c.tool = crate::editor::Tool::Pan;
        c.viewport = crate::viewport::Viewport {
            origin: Point::default(),
            scale: 1.,
        };
        c.client_size = Some(Point {
            x: SIZE.0 as f32,
            y: SIZE.1 as f32,
        });
        assert!(
            c.translation.is_some(),
            "static layer must replace the legacy Surface"
        );
    }
    doc
}

pub(super) unsafe fn edit(doc: &document_window::DocumentWindow) {
    let hwnd = doc.window.0;
    let dpi = GetDpiForWindow(hwnd).max(1) as u32;
    let pos = LPARAM(((72 * dpi / 96) << 16 | (76 * dpi / 96)) as isize);
    for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
        assert!(translation_gesture::dispatch(hwnd, &doc.state, msg, WPARAM(0), pos).is_some());
    }
    let edit = FindWindowExW(Some(hwnd), None, w!("EDIT"), PCWSTR::null()).unwrap();
    let mut initial = [0; 32];
    let n = GetWindowTextW(edit, &mut initial) as usize;
    assert_eq!(String::from_utf16(&initial[..n]).unwrap(), BEFORE);
    SetWindowTextW(edit, &HSTRING::from(AFTER)).unwrap();
    translation_inline_edit::finish(hwnd, &doc.state, true).unwrap();
    assert!(!IsWindow(Some(edit)).as_bool());
}

#[test]
fn translation_inline_edit_preserves_ocr_digest_and_persists() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let doc = pin(false, false);
        let attachment_before = {
            let owner = doc.state.extension_document.borrow();
            let mut fields = serde_json::Map::new();
            owner.snapshot().write(&mut fields).unwrap();
            fields.remove("extensionState").unwrap()
        };
        edit(&doc);
        let cancel = AtomicBool::new(false);
        let png = export::png_raw(&base(), &cancel).unwrap();
        let url = crate::loom_base64::encode_png_data_url(&png, &cancel).unwrap();
        let mut unit =
            json!({"id":"translated","x":10,"y":20,"w":SIZE.0,"h":SIZE.1,"src":url.as_str()});
        {
            let owner = doc.state.extension_document.borrow();
            assert!(visual::source_current(
                &owner.store,
                &owner.store.items()[1],
                0
            ));
            owner
                .snapshot()
                .write(unit.as_object_mut().unwrap())
                .unwrap();
        }
        assert_eq!(
            unit["extensionState"], attachment_before,
            "both original attachment payloads must be unchanged"
        );
        let bytes = serde_json::to_vec(&json!({"stickers":[unit],"links":[]})).unwrap();
        let candidate = session_candidate::prepare(bytes, None, &cancel).unwrap();
        let vectors = session_candidate::VectorCandidate::prepare(candidate, &cancel).unwrap();
        let restored = session_binding::Bound::prepare_for(vectors, None, &cancel)
            .ok()
            .unwrap()
            .into_parts_for(None, &cancel)
            .ok()
            .unwrap()
            .prepare_states(&cancel)
            .unwrap();
        let state = &restored.states[0];
        extension_document::observe(state);
        let key = {
            let owner = state.extension_document.borrow();
            assert!(visual::source_current(
                &owner.store,
                &owner.store.items()[1],
                0
            ));
            let key = translation_blocks::source_key(&owner.store, owner.revision()).unwrap();
            assert_eq!(owner.translations.load(&key).unwrap().edit(0), Some(AFTER));
            key
        };
        assert!(state
            .canvas
            .borrow_mut()
            .editor
            .crop_to(Rect {
                x: 1.,
                y: 0.,
                width: 220.,
                height: 100.
            })
            .unwrap());
        extension_document::observe(state);
        let owner = state.extension_document.borrow();
        assert_eq!(owner.revision(), Some(1));
        assert!(owner.translations.load(&key).is_none());
        let mut fields = serde_json::Map::new();
        owner.snapshot().write(&mut fields).unwrap();
        assert!(!fields.contains_key("translationUserEdits"));
        assert_eq!(fields["extensionState"], attachment_before);
        translation_layer::change(doc.window.0, &doc.state, |table, blocks| {
            table.change(&blocks.key, 0, None)
        })
        .unwrap();
        assert_eq!(
            doc.state
                .canvas
                .borrow()
                .translation
                .as_ref()
                .unwrap()
                .render
                .0
                .blocks[0]
                .text,
            BEFORE
        );
    }
}
