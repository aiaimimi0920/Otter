//! Single-step undoable worker execution for `合并图层`, `合并所有图层`, and `删除图层`.
use super::*;
use crate::{
    desktop::{
        display_snapshot, export::style::Snapshot, pin_palette_source, translation_layer, Apartment,
    },
    editor::scene_tree::{LayerClipboardPayload, SceneNodeId},
};
use std::sync::atomic::AtomicBool;
use windows::Win32::{
    Foundation::{E_INVALIDARG, HWND},
    Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory, WICRect},
    System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
};

fn compose_unframed_editor(image: &Image, editor: &Editor, stop: &AtomicBool) -> Result<Image> {
    let _apartment = Apartment::new()?;
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let composed = Snapshot::default().compose_cancellable(image, editor, &wic, 1.0, stop)?;
    let (mut width, mut height) = (0, 0);
    unsafe {
        composed.bitmap.GetSize(&mut width, &mut height)?;
    }
    let stride = width
        .checked_mul(4)
        .ok_or_else(|| Error::from(E_INVALIDARG))?;
    let count = crate::viewport::checked_image_bytes(width, height)
        .filter(|_| stride != 0 && height != 0)
        .ok_or_else(|| Error::from(E_INVALIDARG))?;
    let (mut bytes, lease) = pin_palette_source::buffer(count)?;
    let rows = (262144 / stride).max(1);
    for (i, strip) in bytes.chunks_mut((rows * stride) as usize).enumerate() {
        pin_palette_source::cancelled(stop)?;
        let rect = WICRect {
            X: 0,
            Y: (i as u32 * rows) as i32,
            Width: width as i32,
            Height: (strip.len() / stride as usize) as i32,
        };
        unsafe {
            composed.bitmap.CopyPixels(&rect, stride, strip)?;
        }
    }
    pin_palette_source::cancelled(stop)?;
    Ok(Image {
        width,
        height,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}

fn compose_merge_payload(
    stamp: DocumentStamp,
    sub: &LayerClipboardPayload,
    stop: &AtomicBool,
) -> Result<Plane> {
    let (editor, stack) = sub.standalone(tr("pin-layer-base")).map_err(failure)?;
    let staged = Prepared::scene(stamp, editor, stack, crate::blur::cancel_check(stop))
        .map_err(failure)?
        .into_new_document();
    let r = staged.layers().ok_or_else(stale)?;
    if staged.elements().is_empty() {
        return Ok(Plane {
            size: r.size,
            offset: (0, 0),
            pixels: r.base.clone(),
        });
    }
    let base_img = Image {
        width: r.size.0,
        height: r.size.1,
        pixels: r.base.clone(),
    };
    let merged = compose_unframed_editor(&base_img, &staged.export_snapshot(), stop)?;
    Ok(Plane {
        size: (merged.width, merged.height),
        offset: (0, 0),
        pixels: merged.pixels,
    })
}

#[inline(never)]
pub(super) unsafe fn delete_nodes(
    app: &Application,
    hwnd: HWND,
    nodes: &[SceneNodeId],
) -> Result<()> {
    let d = document(app, hwnd)?;
    let captured = payload::capture_layer_payload(&d.state, nodes)?;
    let (stamp, mut candidate) = payload::snapshot(&d.state)?;
    let plan = worker::run(d, move |stop| {
        let stack = candidate
            .remove_scene_payload(&captured, tr("pin-layer-base"))
            .map_err(failure)?;
        Prepared::scene(stamp, candidate, stack, crate::blur::cancel_check(stop)).map_err(failure)
    })?;
    payload::commit(app, hwnd, plan)
}

#[inline(never)]
pub(super) unsafe fn merge_all(app: &Application, hwnd: HWND) -> Result<()> {
    let d = document(app, hwnd)?;
    if !display_snapshot::ready(&d.state) {
        return Err(stale());
    }
    let (stamp, doc_image, doc_editor) = {
        let mut c = d.state.canvas.try_borrow_mut().map_err(|_| stale())?;
        if c.editor.draft().is_some()
            || translation_layer::visible(&c, None).is_some()
            || !c.editor.can_merge_all_scene(tr("pin-layer-base"))
        {
            return Err(stale());
        }
        let stamp = c.editor.document_stamp();
        let (image, export_ed) = display_snapshot::capture(&c, None).ok_or_else(stale)?;
        (stamp, image, export_ed)
    };
    let plan = worker::run(d, move |stop| {
        let flat = if doc_editor.elements().is_empty() && doc_editor.scene_paint_order().is_none() {
            doc_image
        } else {
            compose_unframed_editor(&doc_image, &doc_editor, stop)?
        };
        let mut stack = LayerStack::from_base(
            (flat.width, flat.height),
            flat.pixels,
            tr("pin-layer-base").to_owned(),
        )
        .map_err(failure)?;
        stack.layers[0].locked = true;
        Prepared::scene(
            stamp,
            Editor::default(),
            stack,
            crate::blur::cancel_check(stop),
        )
        .map_err(failure)
    })?;
    payload::commit(app, hwnd, plan)
}

#[inline(never)]
pub(super) unsafe fn merge_selected(
    app: &Application,
    hwnd: HWND,
    nodes: &[SceneNodeId],
) -> Result<()> {
    if nodes.contains(&SceneNodeId::Root) {
        return merge_all(app, hwnd);
    }
    let d = document(app, hwnd)?;
    let (stamp, mut candidate) = payload::snapshot(&d.state)?;
    let targets = candidate
        .resolve_merge_targets(nodes, tr("pin-layer-base"))
        .map_err(failure)?;
    // If the resolved targets cover every visible/existing node in an unlocked Pin, delegate to
    // full-document unframed composition so image-sampling annotations (Blur/Mosaic/Magnifier)
    // sample the true composite.
    let covers_all = {
        let mut probe = candidate.session_snapshot();
        probe.reconcile_scene_tree();
        targets.len() == probe.flatten_scene_rows("", "").len().saturating_sub(1)
            && probe.can_merge_all_scene(tr("pin-layer-base"))
    };
    if covers_all {
        return merge_all(app, hwnd);
    }
    let exact_payload = candidate
        .capture_exact_merge_payload(&targets, tr("pin-layer-base"))
        .map_err(failure)?;
    let sub_stamp = stamp.clone();
    let plan = worker::run(d, move |stop| {
        let plane = compose_merge_payload(sub_stamp, &exact_payload, stop)?;
        let stack = candidate
            .replace_merged_scene(
                &targets,
                tr("pin-layer-base"),
                tr("pin-layer-merged"),
                plane,
            )
            .map_err(failure)?;
        Prepared::scene(stamp, candidate, stack, crate::blur::cancel_check(stop)).map_err(failure)
    })?;
    payload::commit(app, hwnd, plan)
}
