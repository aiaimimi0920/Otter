//! Session-only directed links. IDs identify documents; HWNDs are resolved afresh
//! after every worker boundary. Projection cells never own source pixels.
use super::*;
use crate::{editor::scene_tree::LayerClipboardPayload, pixels::Storage, workspace_id::UnitId};
use std::{
    collections::{HashMap, HashSet},
    sync::Weak,
};

struct PinSourceLink {
    link_id: u64,
    source_unit: UnitId,
    target_unit: UnitId,
    target_layer_id: u64,
    color_rgb: u32,
    last_source_stamp: DocumentStamp,
    last_pixels: Weak<Storage>,
    editable: LayerClipboardPayload,
}

#[derive(Default)]
pub(in crate::desktop::application) struct Registry {
    next: u64,
    links: Vec<PinSourceLink>,
}

impl Registry {
    pub(super) fn reachable(&self, from: &UnitId, to: &UnitId) -> bool {
        let mut pending = vec![from.clone()];
        let mut visited = HashSet::new();
        while let Some(u) = pending.pop() {
            if &u == to {
                return true;
            }
            if visited.insert(u.clone()) {
                pending.extend(
                    self.links
                        .iter()
                        .filter(|l| l.source_unit == u)
                        .map(|l| l.target_unit.clone()),
                );
            }
        }
        false
    }

    // Only insertion can change the topological order. Removals preserve it.
    fn sort(&mut self) {
        let mut depths = HashMap::<UnitId, usize>::new();
        loop {
            let mut changed = false;
            for l in &self.links {
                let depth = depths.get(&l.source_unit).copied().unwrap_or(0) + 1;
                let dst = depths.entry(l.target_unit.clone()).or_default();
                if *dst < depth {
                    *dst = depth;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut keys: Vec<u128> = self
            .links
            .iter()
            .enumerate()
            .map(|(i, l)| {
                ((depths[&l.target_unit] as u32 as u128) << 96)
                    | ((l.link_id as u128) << 32)
                    | (i as u128)
            })
            .collect();
        otter_core::sort::u128s(&mut keys);
        let mut order: Vec<usize> = keys.into_iter().map(|k| k as u32 as usize).collect();
        otter_core::sort::apply_permutation(&mut self.links, &mut order);
    }
}

unsafe fn project(app: &Application) {
    for d in &app.documents {
        let s = &d.state;
        let color = app
            .source_links
            .links
            .iter()
            .find(|l| l.source_unit == s.unit_id)
            .map(|l| l.color_rgb);
        let targets = app
            .source_links
            .links
            .iter()
            .filter(|l| l.target_unit == s.unit_id)
            .map(|l| (l.target_layer_id, l.color_rgb))
            .collect();
        let changed = s.source_link_color.replace(color) != color
            || *s.linked_target_layers.borrow() != targets;
        if changed {
            *s.linked_target_layers.borrow_mut() = targets;
            if d.is_alive() {
                let _ = InvalidateRect(Some(d.window.0), None, false);
                crate::desktop::tool_panel::refresh(d.window.0);
            }
        }
    }
}

pub(super) unsafe fn compose(
    app: &Application,
    h: HWND,
) -> Result<(Image, DocumentStamp, LayerClipboardPayload)> {
    let d = document(app, h)?;
    let (source, evidence) = Source::capture_document(&d.state).ok_or_else(stale)?;
    let stamp = d.state.canvas.borrow().editor.document_stamp();
    let editable =
        capture_layer_payload(&d.state, &[crate::editor::scene_tree::SceneNodeId::Root])?;
    let image = worker::run(d, move |stop| source.compose(stop))?;
    if !evidence.current(&document(app, h)?.state) {
        return Err(stale());
    }
    Ok((image, stamp, editable))
}

pub(in crate::desktop) unsafe fn link_pin_into_target_pin(
    app: &mut Application,
    source: HWND,
    target: HWND,
    pt: Option<POINT>,
) -> Result<()> {
    let a = document(app, source)?.state.unit_id.clone();
    let b = document(app, target)?.state.unit_id.clone();
    if app.source_links.reachable(&b, &a) {
        return Err(failure(LayerError::Boundary));
    }
    let id = app.source_links.next.checked_add(1).ok_or_else(stale)?;
    let color_rgb = next_color(app, &a);
    let (im, stamp, editable) = compose(app, source)?;
    let last_pixels = im.pixels.downgrade();
    let size = (im.width, im.height);
    let layer = Layer::new(
        1,
        format!("{} · #{id}", tr("pin-layer-source-link")),
        Plane {
            size,
            offset: (0, 0),
            pixels: im.pixels,
        },
    );
    paste_layer_payload_into_pin(
        app,
        target,
        &LayerClipboardPayload::from_images(size, vec![layer]),
        pt,
    )?;
    let layer_id = document(app, target)?
        .state
        .canvas
        .borrow()
        .editor
        .pin_layers()
        .ok_or_else(stale)?
        .selected;
    app.source_links.next = id;
    app.source_links.links.push(PinSourceLink {
        link_id: id,
        source_unit: a,
        target_unit: b,
        target_layer_id: layer_id,
        color_rgb,
        last_source_stamp: stamp,
        last_pixels,
        editable,
    });
    app.source_links.sort();
    project(app);
    Ok(())
}

pub(super) fn next_color(app: &Application, unit: &UnitId) -> u32 {
    let colors = [0x38bdf8, 0xc084fc, 0xfb923c, 0x34d399];
    app.source_links
        .links
        .iter()
        .find(|l| &l.source_unit == unit)
        .map_or(colors[app.source_links.next as usize % colors.len()], |l| {
            l.color_rgb
        })
}

pub(in crate::desktop) unsafe fn unlink_for_pin_or_layers(
    app: &mut Application,
    hwnd: HWND,
    layer_ids: Option<Vec<u64>>,
) -> Result<()> {
    sync_source_links(app);
    let unit = &document(app, hwnd)?.state.unit_id;
    let mut groups = HashMap::<UnitId, Vec<_>>::new();
    for l in &app.source_links.links {
        if match &layer_ids {
            Some(ids) => l.target_unit == *unit && ids.contains(&l.target_layer_id),
            None => l.source_unit == *unit,
        } {
            groups.entry(l.target_unit.clone()).or_default().push((
                l.link_id,
                l.target_layer_id,
                l.editable.clone(),
            ));
        }
    }
    // Stage every affected document before severing any link.
    let mut plans = Vec::new();
    for (unit, links) in groups {
        let h = app.source_window(&unit).ok_or_else(stale)?;
        let d = document(app, h)?;
        let (stamp, mut editor) = payload::snapshot(&d.state)?;
        let mut stack = editor.scene_stack(tr("pin-layer-base")).map_err(failure)?;
        let ids: Vec<_> = links.iter().map(|l| l.0).collect();
        let plan = worker::run(d, move |stop| {
            for (_, id, p) in links {
                p.expand_link(&mut editor, &mut stack, id)
                    .map_err(failure)?;
            }
            Prepared::scene(stamp, editor, stack, || {
                stop.load(std::sync::atomic::Ordering::Acquire)
            })
            .map_err(failure)
        })?;
        plans.push((h, ids, plan));
    }
    for (h, _, plan) in &plans {
        if !document(app, *h)?
            .state
            .canvas
            .borrow()
            .editor
            .can_commit_layers(plan)
        {
            return Err(stale());
        }
    }
    for (h, ids, plan) in plans {
        payload::commit(app, h, plan)?;
        app.source_links.links.retain(|l| !ids.contains(&l.link_id));
        project(app);
    }
    Ok(())
}

unsafe fn update(
    app: &Application,
    source: HWND,
    target: HWND,
    id: u64,
) -> Result<(DocumentStamp, Weak<Storage>, LayerClipboardPayload)> {
    let d = document(app, target)?;
    let (target_stamp, mut editor) = payload::snapshot(&d.state)?;
    let mut stack = editor.scene_stack(tr("pin-layer-base")).map_err(failure)?;
    let index = stack.index(id).map_err(failure)?;
    let (image, stamp, editable) = compose(app, source)?;
    let pixels = image.pixels.downgrade();
    let layer = &mut stack.layers[index];
    layer.size = (image.width, image.height);
    layer.pixels = image.pixels;
    editor.reconcile_scene_tree();
    let plan = worker::run(d, move |stop| {
        Prepared::scene(target_stamp, editor, stack, || {
            stop.load(std::sync::atomic::Ordering::Acquire)
        })
        .map_err(failure)
    })?;
    if !stamp.matches(&document(app, source)?.state.canvas.borrow().editor) {
        return Err(stale());
    }
    let d = document(app, target)?;
    if !d
        .state
        .canvas
        .borrow_mut()
        .editor
        .refresh_link_plane(plan, id)
    {
        return Err(stale());
    }
    refresh(d);
    Ok((stamp, pixels, editable))
}

pub(in crate::desktop) unsafe fn sync_source_links(app: &mut Application) {
    if app.source_links.links.is_empty() {
        return;
    }
    let mut removed = false;
    let mut links = std::mem::take(&mut app.source_links.links);
    links.retain_mut(|link| {
        let live = |id: &UnitId| {
            app.documents
                .iter()
                .find(|d| &d.state.unit_id == id && d.is_alive())
        };
        let Some((a, b)) = live(&link.source_unit).zip(live(&link.target_unit)) else {
            removed = true;
            return false;
        };
        let dirty = {
            let ca = a.state.canvas.borrow();
            let cb = b.state.canvas.borrow();
            let Some(layer) = cb
                .editor
                .pin_layers()
                .and_then(|s| s.layers.iter().find(|l| l.id == link.target_layer_id))
            else {
                removed = true;
                return false;
            };
            ca.editor.draft().is_none()
                && cb.editor.draft().is_none()
                && (!link.last_source_stamp.matches(&ca.editor)
                    || !link.last_pixels.ptr_eq(&layer.pixels.downgrade()))
        };
        if dirty {
            match update(app, a.window.0, b.window.0, link.target_layer_id) {
                Ok((stamp, pixels, editable)) => {
                    link.editable = editable;
                    link.last_source_stamp = stamp;
                    link.last_pixels = pixels;
                }
                Err(e) if e.code() == E_ABORT => {}
                Err(e) => eprintln!("native-source-link {}: {e}", link.link_id),
            }
        }
        true
    });
    app.source_links.links = links;
    if removed {
        project(app);
    }
}
