//! Prepare hidden windows and both sides of each transfer before any publication.
use super::*;
use crate::{pin_geometry::PinRect, viewport::Point};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, ScreenToClient, MONITOR_DEFAULTTONULL};

pub(super) fn capacity(app: &mut Application) -> Result<()> {
    if app.documents.len() >= crate::workspace::MAX_UNITS {
        return Err(failure(LayerError::Budget));
    }
    app.documents
        .try_reserve(1)
        .map_err(|_| failure(LayerError::Budget))
}
pub(super) unsafe fn publish(app: &mut Application, d: DocumentWindow) {
    let h = d.window.0;
    app.documents.push(d);
    app.sync_capture_windows();
    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
}
pub(super) unsafe fn register(app: &mut Application, d: &DocumentWindow) -> Result<()> {
    if !d.is_alive() {
        return Err(stale());
    }
    app.workspace
        .add_units([d.state.unit_id.clone()])
        .map_err(|_| stale())
}

pub(super) unsafe fn new_candidate(
    app: &mut Application,
    hwnd: HWND,
    plan: Prepared,
) -> Result<()> {
    capacity(app)?;
    let base = plan.preview();
    let image = Image {
        width: base.size.0,
        height: base.size.1,
        pixels: base.base.clone(),
    };
    let state = State::new(Some(image), true)?;
    let staged = app.prepare_window(state, true)?;
    let source = document(app, hwnd)?;
    if !source.state.canvas.borrow().editor.can_commit_layers(&plan) {
        return Err(stale());
    }
    staged.state.canvas.borrow_mut().editor = plan.into_new_document();
    register(app, &staged)?;
    crate::desktop::tool_panel::refresh(staged.window.0);
    publish(app, staged);
    Ok(())
}

unsafe fn drop_target(app: &Application, hwnd: HWND, point: POINT) -> Result<Option<HWND>> {
    if MonitorFromPoint(point, MONITOR_DEFAULTTONULL).is_invalid() {
        return Err(stale());
    }
    let hit = GetAncestor(WindowFromPoint(point), GA_ROOT);
    if hit == hwnd {
        return Err(stale());
    }
    if app.documents.iter().any(|d| d.window.0 == hit) {
        document(app, hit)?;
        return Ok(Some(hit));
    }
    let mut pid = 0;
    if !hit.is_invalid() {
        GetWindowThreadProcessId(hit, Some(&mut pid));
    }
    if pid == std::process::id() {
        return Err(stale());
    }
    Ok(None)
}
pub(super) unsafe fn placement(
    target: &DocumentWindow,
    screen: POINT,
    size: (u32, u32),
    plane_size: (u32, u32),
) -> Result<(i32, i32)> {
    placement_on(target.window.0, &target.state, screen, size, plane_size)
}

pub(super) unsafe fn placement_on(
    hwnd: HWND,
    state: &State,
    mut screen: POINT,
    size: (u32, u32),
    plane_size: (u32, u32),
) -> Result<(i32, i32)> {
    if !ScreenToClient(hwnd, &mut screen).as_bool() {
        return Err(stale());
    }
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds)?;
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
    if dpi == 0 {
        return Err(stale());
    }
    let viewport =
        crate::desktop::pin_window::fitted_viewport(hwnd, state, (bounds.right, bounds.bottom))
            .ok_or_else(stale)?;
    let dip = 96.0 / dpi as f32;
    let point = viewport.image_point(Point {
        x: screen.x as f32 * dip,
        y: screen.y as f32 * dip,
    });
    let c = state.canvas.borrow();
    let view = c
        .editor
        .annotation_frame()
        .or_else(|| c.editor.visible_frame())
        .ok_or_else(stale)?;
    let x = (f64::from(point.x) - view.x) * f64::from(size.0) / view.width;
    let y = (f64::from(point.y) - view.y) * f64::from(size.1) / view.height;
    if !(0.0..size.0 as f64).contains(&x) || !(0.0..size.1 as f64).contains(&y) {
        return Err(stale());
    }
    Ok((
        x.floor() as i32 - plane_size.0 as i32 / 2,
        y.floor() as i32 - plane_size.1 as i32 / 2,
    ))
}

/// Window movement and DPI transitions are not necessarily editor revisions.
/// A pointer hit is valid only for the exact document and frame hit on release.
struct Destination {
    hwnd: HWND,
    frame: PinRect,
    dpi: u32,
    stamp: crate::desktop::display_snapshot::Stamp,
}
impl Destination {
    unsafe fn freeze(app: &Application, hwnd: HWND) -> Result<Self> {
        let doc = document(app, hwnd)?;
        let frame = crate::desktop::pin_settings_history::frame(hwnd)?;
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
        let stamp = crate::desktop::display_snapshot::Stamp::geometry(&doc.state.canvas.borrow());
        Ok(Self {
            hwnd,
            frame,
            dpi,
            stamp,
        })
    }

    unsafe fn current<'a>(&self, app: &'a Application) -> Result<&'a DocumentWindow> {
        let doc = document(app, self.hwnd)?;
        if self.frame != crate::desktop::pin_settings_history::frame(self.hwnd)?
            || self.dpi != windows::Win32::UI::HiDpi::GetDpiForWindow(self.hwnd)
            || !self.stamp.matches(&doc.state.canvas.borrow(), None)
        {
            return Err(stale());
        }
        Ok(doc)
    }
}

pub(super) unsafe fn drop_layer(
    app: &mut Application,
    hwnd: HWND,
    frozen: Frozen,
    point: POINT,
    copy: bool,
    id: u64,
) -> Result<()> {
    let dest = drop_target(app, hwnd, point)?
        .map(|hit| Destination::freeze(app, hit))
        .transpose()?;
    let source = document(app, hwnd)?;
    let name = frozen.stack.layers[frozen.stack.index(id).map_err(failure)?]
        .name
        .clone();
    let stamp = frozen.stamp.clone();
    let ((mut plane, opacity), remaining) = worker::run(source, move |stop| {
        let plane = frozen.stack.detached(id, copy).map_err(failure)?;
        let remaining = if copy {
            None
        } else {
            let stack = frozen.stack.removing(id).map_err(failure)?;
            Some(worker::compose(stamp, stack, stop)?)
        };
        Ok((plane, remaining))
    })?;
    if let Some(dest) = dest {
        let target = dest.hwnd;
        let d = dest.current(app)?;
        let other = Frozen::capture(d)?;
        plane.offset = placement(d, point, other.stack.size, plane.size)?;
        let right = worker::run(d, move |stop| {
            let next = other
                .stack
                .adding_with_opacity(name, plane, opacity)
                .map_err(failure)?;
            worker::compose(other.stamp, next, stop)
        })?;
        let a = document(app, hwnd)?;
        let b = dest.current(app)?;
        if drop_target(app, hwnd, point)? != Some(target)
            || !frozen.stamp.matches(&a.state.canvas.borrow().editor)
        {
            return Err(stale());
        }
        if let Some(left) = remaining {
            let changed = a.state.canvas.borrow_mut().editor.commit_pin_transfer(
                left,
                &mut b.state.canvas.borrow_mut().editor,
                right,
            );
            if !changed {
                return Err(stale());
            }
            refresh(a);
            refresh(b);
        } else {
            apply(app, target, right)?;
        }
        return Ok(());
    }

    capacity(app)?;
    let (w, h) = plane.size;
    let scale = (1200.0 / w as f64).min(800.0 / h as f64).min(1.0);
    let width = (scale * w as f64).round().max(1.0) as u32;
    let height = (scale * h as f64).round().max(1.0) as u32;
    let frame = PinRect {
        x: point.x.saturating_sub(width as i32 / 2),
        y: point.y.saturating_sub(height as i32 / 2),
        width,
        height,
    };
    let mut stack =
        LayerStack::from_base(plane.size, plane.pixels.clone(), name).map_err(failure)?;
    stack.layers[0].opacity = opacity;
    let state = State::new(
        Some(Image {
            width: w,
            height: h,
            pixels: plane.pixels,
        }),
        true,
    )?;
    let stamp = state.canvas.borrow().editor.document_stamp();
    let right = worker::run(document(app, hwnd)?, move |stop| {
        worker::compose(stamp, stack, stop)
    })?;
    let staged = app.prepare_window_at(state, true, frame)?;
    if drop_target(app, hwnd, point)?.is_some() {
        return Err(stale());
    }
    if !frozen
        .stamp
        .matches(&document(app, hwnd)?.state.canvas.borrow().editor)
    {
        return Err(stale());
    }
    publish_transfer(app, hwnd, staged, remaining, right)
}

pub(super) unsafe fn publish_transfer(
    app: &mut Application,
    hwnd: HWND,
    staged: DocumentWindow,
    remaining: Option<Prepared>,
    right: Prepared,
) -> Result<()> {
    if let Some(left) = remaining {
        app.detached_layers
            .try_reserve(1)
            .map_err(|_| failure(LayerError::Budget))?;
        let source = document(app, hwnd)?;
        let owner = source.state.unit_id.clone();
        let canvas = source.state.canvas.clone();
        let mut a = canvas.try_borrow_mut().map_err(|_| stale())?;
        let mut b = staged.state.canvas.try_borrow_mut().map_err(|_| stale())?;
        if !a.editor.can_commit_layers(&left) || !b.editor.can_commit_layers(&right) {
            return Err(stale());
        }
        register(app, &staged)?;
        // No HWND calls or fallible work between topology publication and the paired swap.
        assert!(a.editor.commit_pin_transfer(left, &mut b.editor, right));
        b.sync_raster_source();
        b.record_applied_frame();
        staged.state.hit_region.borrow_mut().invalidate();
        let marker = a.editor.layer_pair_marker(false).unwrap();
        drop(a);
        drop(b);
        app.detached_layers.push(Detached {
            owner,
            child: staged.state.unit_id.clone(),
            marker,
            parked: None,
        });
    } else {
        staged.state.canvas.borrow_mut().editor = right.into_new_document();
        register(app, &staged)?;
    }
    crate::desktop::tool_panel::refresh(staged.window.0);
    publish(app, staged);
    if let Some(d) = app
        .documents
        .iter()
        .find(|d| d.window.0 == hwnd && d.is_alive())
    {
        refresh(d);
    }
    Ok(())
}
