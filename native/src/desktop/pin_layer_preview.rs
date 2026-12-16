//! Paint-only candidates share immutable planes. Never swap them into the
//! document: clipboard, autosave, history and source-link capture stay committed.
use super::*;
use crate::{
    desktop::canvas::Canvas,
    editor::scene_tree::{DropZone, LayerClipboardPayload as Payload, SceneNodeId as Node},
    viewport::Viewport,
};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

const ALPHA: f32 = 0.65;
const CYAN: u32 = 0x19ccff;
pub(in crate::desktop) struct Scene {
    pub(in crate::desktop) stamp: DocumentStamp,
    pub(in crate::desktop) editor: Editor,
    bounds: Option<(i32, i32, i32, i32)>,
    pub(super) color: u32,
}
impl Scene {
    pub(in crate::desktop) unsafe fn outline(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        vp: Viewport,
    ) {
        let Some((x, y, r, b)) = self.bounds else {
            return;
        };
        let rect = D2D_RECT_F {
            left: vp.origin.x + x as f32 * vp.scale,
            top: vp.origin.y + y as f32 * vp.scale,
            right: vp.origin.x + r as f32 * vp.scale,
            bottom: vp.origin.y + b as f32 * vp.scale,
        };
        let channel = |bits: u32| ((self.color >> bits) & 255) as f32 / 255.;
        brush.SetColor(&D2D1_COLOR_F {
            r: channel(16),
            g: channel(8),
            b: channel(0),
            a: 0.72,
        });
        target.DrawRectangle(&rect, brush, 1.2, None);
    }
}

pub(in crate::desktop) fn transform(c: &mut Canvas, edit: Edit) {
    c.layer_preview = (|| {
        let mut editor = c.editor.session_snapshot();
        let alpha = if matches!(edit, Edit::Opacity(_)) {
            1.
        } else {
            ALPHA
        };
        editor
            .preview_transform(edit, tr("pin-layer-base"), alpha)
            .ok()?;
        Some(Box::new(Scene {
            stamp: c.editor.document_stamp(),
            editor,
            bounds: None,
            color: CYAN,
        }))
    })();
}

pub(super) unsafe fn placement(
    hwnd: HWND,
    s: &State,
    size: (u32, u32),
    payload: &Payload,
    point: Option<POINT>,
) -> Result<(i32, i32)> {
    if point.is_none() && payload.size == size {
        return Ok((0, 0));
    }
    let dest = match point {
        Some(pt) => transfer::placement_on(hwnd, s, pt, size, (0, 0))?,
        None => (size.0 as i32 / 2, size.1 as i32 / 2),
    };
    let center = if payload.size == (0, 0) {
        (0, 0)
    } else {
        payload.center()
    };
    Ok((dest.0 - center.0, dest.1 - center.1))
}

struct Target {
    owner: HWND,
    hwnd: HWND,
    canvas: Weak<RefCell<Canvas>>,
}
struct Request {
    owner: HWND,
    point: POINT,
    nodes: Option<Vec<Node>>,
}
struct Cached {
    owner: HWND,
    stamp: DocumentStamp,
    nodes: Option<Vec<Node>>,
    payload: Rc<Payload>,
}
thread_local! {
    static TARGET:RefCell<Option<Target>>=const{RefCell::new(None)};
    static REQUEST:RefCell<Option<Request>>=const{RefCell::new(None)};
    static CACHE:RefCell<Option<Cached>>=const{RefCell::new(None)};
}

unsafe fn clear(owner: HWND) {
    let Some(t) = TARGET.with_borrow_mut(|t| t.take_if(|t| t.owner == owner)) else {
        return;
    };
    if let Some(canvas) = t.canvas.upgrade() {
        if let Ok(mut c) = canvas.try_borrow_mut() {
            c.layer_preview = None;
        }
        let _ = InvalidateRect(Some(t.hwnd), None, false);
    }
}

pub(in crate::desktop) unsafe fn cancel(owner: HWND) {
    REQUEST.with_borrow_mut(|slot| slot.take_if(|r| r.owner == owner));
    CACHE.with_borrow_mut(|slot| slot.take_if(|r| r.owner == owner));
    clear(owner);
}

unsafe fn show(owner: HWND, hwnd: HWND, s: &State, scene: Scene) -> Result<()> {
    clear(owner);
    s.canvas
        .try_borrow_mut()
        .map_err(|_| stale())?
        .layer_preview = Some(Box::new(scene));
    TARGET.replace(Some(Target {
        owner,
        hwnd,
        canvas: Rc::downgrade(&s.canvas),
    }));
    let _ = InvalidateRect(Some(hwnd), None, false);
    Ok(())
}

pub(in crate::desktop) unsafe fn reorder(
    owner: HWND,
    s: &State,
    source: &Node,
    target: &Node,
    zone: DropZone,
) -> Result<()> {
    cancel(owner);
    let (stamp, mut editor) = payload::snapshot(s)?;
    if !editor
        .move_scene_node(source, target, zone)
        .map_err(|_| stale())?
    {
        return Err(stale());
    }
    let base = tr("pin-layer-base");
    let nodes = std::slice::from_ref(source);
    let bounds = editor
        .capture_scene_payload(nodes, base)
        .map_err(failure)?
        .bounds();
    let stack = editor.scene_stack(base).map_err(failure)?;
    editor
        .preview_planes(stack, nodes, ALPHA)
        .map_err(failure)?;
    show(
        owner,
        owner,
        s,
        Scene {
            stamp,
            editor,
            bounds: Some(bounds),
            color: CYAN,
        },
    )
}

pub(in crate::desktop) unsafe fn incoming(
    owner: HWND,
    hwnd: HWND,
    s: &State,
    p: &Payload,
    point: Option<POINT>,
    color: Option<u32>,
) -> Result<()> {
    if !egress::eligible(s) || s.session_end.paused() {
        return Err(stale());
    }
    let (stamp, mut editor) = payload::snapshot(s)?;
    let mut stack = editor.scene_stack(tr("pin-layer-base")).map_err(failure)?;
    let (dx, dy) = placement(hwnd, s, stack.size, p, point)?;
    p.append(&mut editor, &mut stack, (dx, dy))
        .map_err(failure)?;
    let nodes = editor.selected_scene_nodes();
    editor
        .preview_planes(stack, &nodes, ALPHA)
        .map_err(failure)?;
    let (x, y, r, b) = p.bounds();
    show(
        owner,
        hwnd,
        s,
        Scene {
            stamp,
            editor,
            bounds: Some((x + dx, y + dy, r + dx, b + dy)),
            color: color.unwrap_or(CYAN),
        },
    )
}

// Coalesce mouse motion; resolve workspace membership only on the owning UI loop.
pub(in crate::desktop) unsafe fn request(owner: HWND, point: POINT, nodes: Option<Vec<Node>>) {
    REQUEST.replace(Some(Request {
        owner,
        point,
        nodes,
    }));
    let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
}
pub(super) unsafe fn flush(app: &Application) {
    let Some(r) = REQUEST.take() else { return };
    if cross(app, &r).is_err() {
        clear(r.owner);
    }
}
unsafe fn cross(app: &Application, r: &Request) -> Result<()> {
    let (hwnd, canvas) = resolve_pin_drop_target(app, r.owner, r.point).ok_or_else(stale)?;
    let source = &document(app, r.owner)?.state;
    let target = &document(app, hwnd)?.state;
    let link = r.nodes.is_none();
    if link && app.source_links.reachable(&target.unit_id, &source.unit_id) {
        return Err(stale());
    }
    let cached = CACHE.with_borrow(|slot| {
        slot.as_ref()
            .filter(|c| {
                c.owner == r.owner
                    && c.nodes == r.nodes
                    && c.stamp.matches(&source.canvas.borrow().editor)
            })
            .map(|c| c.payload.clone())
    });
    let p = if let Some(p) = cached {
        p
    } else {
        let payload = if let Some(nodes) = &r.nodes {
            capture_layer_payload(source, nodes)?
        } else {
            let (im, _, _) = links::compose(app, r.owner)?;
            let size = (im.width, im.height);
            Payload::from_images(
                size,
                vec![Layer::new(
                    1,
                    tr("pin-layer-source-link").into(),
                    Plane {
                        size,
                        offset: (0, 0),
                        pixels: im.pixels,
                    },
                )],
            )
        };
        let payload = Rc::new(payload);
        CACHE.replace(Some(Cached {
            owner: r.owner,
            stamp: source.canvas.borrow().editor.document_stamp(),
            nodes: r.nodes.clone(),
            payload: payload.clone(),
        }));
        payload
    };
    incoming(
        r.owner,
        hwnd,
        target,
        &p,
        canvas.then_some(r.point),
        link.then(|| links::next_color(app, &source.unit_id)),
    )
}
