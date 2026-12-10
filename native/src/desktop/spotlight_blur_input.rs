//! Asynchronous background-blur pipeline for Spotlight depth-of-field (`SPOT_BLUR`, 0..=48 px).
//! Computes full-frame `BlurImage` off the UI thread with latest-wins cancellation and silent session hydration.
use super::{canvas::Canvas, State};
use crate::{
    blur::{BlurError, Region},
    blur_image::BlurImage,
    blur_job::{Completed, JobError, Request},
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{E_INVALIDARG, HWND},
        Graphics::Gdi::InvalidateRect,
        UI::WindowsAndMessaging::{KillTimer, SetTimer},
    },
};

pub(super) const TIMER: usize = 0x4F9F;
const HYDRATE_TARGET: Option<usize> = Some(usize::MAX);

/// Returns true while a submitted value is awaiting publication; the numeric
/// control must retain that value so repeated arrow steps do not restart at the old one.
pub(super) unsafe fn apply(hwnd: HWND, state: &State, raw: Option<&str>) -> Result<bool> {
    let blur_px = raw
        .and_then(|s| s.parse::<u8>().ok())
        .filter(|&v| v <= 48)
        .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid spotlight blur value"))?;
    if blur_px == 0 {
        cancel(hwnd, state);
        let mut canvas = state.canvas.borrow_mut();
        let selected = canvas.selected_index();
        canvas
            .editor
            .set_spotlight_blur(0, None)
            .map_err(|_| Error::new(E_INVALIDARG, "Spotlight blur rejected"))?;
        if let Some(index) = selected {
            canvas.selected = Some((index, canvas.editor.revision()));
        }
        return Ok(false);
    }
    let request = {
        let mut canvas = state.canvas.borrow_mut();
        let current = canvas.editor.spotlight_blur_px() == blur_px;
        if current && canvas.editor.spotlight_blur_image().is_some() {
            drop(canvas);
            cancel(hwnd, state);
            return Ok(false);
        }
        build_request(
            &mut canvas,
            blur_px,
            if current { HYDRATE_TARGET } else { None },
        )
    };
    Ok(request.is_some_and(|req| submit(hwnd, state, req)))
}

/// Lazily hydrate spotlight blur after restoring a session or pasting an editable document.
pub(in crate::desktop) unsafe fn ensure_hydrated(hwnd: HWND, state: &State) {
    let request = {
        let mut canvas = state.canvas.borrow_mut();
        let blur_px = canvas.editor.spotlight_blur_px();
        if !canvas.editor.has_spotlight()
            || blur_px == 0
            || canvas.editor.spotlight_blur_image().is_some()
        {
            return;
        }
        let request_pending = state
            .spotlight_blur_job
            .borrow()
            .current_request()
            .is_some_and(|r| r.stamp.same_document(&canvas.editor));
        if request_pending {
            return;
        }
        build_request(&mut canvas, blur_px, HYDRATE_TARGET)
    };
    if let Some(req) = request {
        submit(hwnd, state, req);
    }
}

pub(super) unsafe fn cancel(hwnd: HWND, state: &State) {
    let busy = {
        let mut job = state.spotlight_blur_job.borrow_mut();
        job.cancel();
        job.is_busy()
    };
    // Keep polling a cancelled worker until its permit and source are reaped.
    if !busy {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    let completed = state.spotlight_blur_job.borrow_mut().poll();
    if !state.spotlight_blur_job.borrow().is_busy() {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
    if let Some(done) = completed {
        accept(hwnd, state, done);
    }
}

fn build_request(canvas: &mut Canvas, blur_px: u8, target: Option<usize>) -> Option<Request> {
    canvas.sync_raster_source();
    let layers = canvas.editor.layers()?.clone();
    Some(Request {
        stamp: canvas.editor.document_stamp(),
        target,
        annotation_frame: canvas.editor.annotation_frame(),
        base_projection: canvas.editor.raster_base_projection(),
        size: layers.size,
        area: Region {
            x: 0,
            y: 0,
            width: layers.size.0,
            height: layers.size.1,
        },
        source: layers,
        sigma: f32::from(blur_px),
        revision: canvas.editor.revision(),
    })
}

unsafe fn submit(hwnd: HWND, state: &State, request: Request) -> bool {
    let was_busy = state.spotlight_blur_job.borrow().is_busy();
    if !was_busy && SetTimer(Some(hwnd), TIMER, 50, None) == 0 {
        eprintln!("native-spotlight-blur: failed to start timer");
        return false;
    }
    let result = state
        .spotlight_blur_job
        .borrow_mut()
        .request_spotlight(request);
    if let Err(err) = result {
        if !was_busy {
            let _ = KillTimer(Some(hwnd), TIMER);
        }
        eprintln!("native-spotlight-blur: request failed: {err:?}");
        return false;
    }
    true
}

unsafe fn accept(hwnd: HWND, state: &State, done: Completed) {
    let pixels = match done.result {
        Ok(pixels) => pixels,
        Err(JobError::Compute(BlurError::Cancelled)) => return,
        Err(err) => {
            eprintln!("native-spotlight-blur: compute failed: {err:?}");
            if done.request.target != HYDRATE_TARGET && state.lifetime.owns(hwnd) {
                super::tool_panel::refresh(hwnd);
            }
            return;
        }
    };
    let blur_px = done.request.sigma.round() as u8;
    let Some(image) = BlurImage::from_working_raster(
        done.request.size,
        done.request.area,
        pixels,
        done.request.sigma,
        done.request.base_projection,
    ) else {
        return;
    };
    let mut retry = None;
    let mut applied = false;
    {
        let mut canvas = state.canvas.borrow_mut();
        if !done.request.stamp.same_document(&canvas.editor) {
            return;
        }
        let same_source = canvas
            .editor
            .layers()
            .is_some_and(|l| done.request.source.same_storage(l))
            && done.request.annotation_frame == canvas.editor.annotation_frame()
            && done.request.base_projection == canvas.editor.raster_base_projection();
        if done.request.target == HYDRATE_TARGET {
            if same_source {
                applied = canvas.editor.hydrate_spotlight_blur(image).unwrap_or(false);
            } else if canvas.editor.has_spotlight()
                && canvas.editor.spotlight_blur_px() > 0
                && canvas.editor.spotlight_blur_image().is_none()
            {
                let px = canvas.editor.spotlight_blur_px();
                retry = build_request(&mut canvas, px, HYDRATE_TARGET);
            }
        } else if same_source
            && canvas.editor.revision() == done.request.revision
            && super::edit_properties::fields::view(&canvas).is_some_and(|v| v.tool.spotlight())
        {
            let selected = canvas.selected_index();
            if canvas
                .editor
                .set_spotlight_blur(blur_px, Some(image))
                .unwrap_or(false)
            {
                if let Some(index) = selected {
                    canvas.selected = Some((index, canvas.editor.revision()));
                }
                applied = true;
            }
        }
    }
    if let Some(req) = retry {
        submit(hwnd, state, req);
    }
    if applied && state.lifetime.owns(hwnd) {
        let _ = InvalidateRect(Some(hwnd), None, false);
        super::tool_panel::refresh(hwnd);
    }
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-surface",
        feature = "test-capture",
        feature = "test-canvas",
        feature = "test-save"
    )
))]
#[path = "spotlight_blur_tests.rs"]
mod tests;
