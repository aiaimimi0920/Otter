//! Single-task delivery for crop/blur and StripCut/StripInsert; retain old views while active and synchronize windows on completion.
use super::{canvas::Canvas, State};
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    blur::BlurError,
    crop_geometry::Rect,
    edit_worker_budget::Permit,
    editor::RasterRefreshPlan,
    editor_canvas_reframe::ReframePlan,
    editor_strip::{StripFill, StripOp, StripPlan},
    raster_reframe::IntRect,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::core::{w, HSTRING};
use windows::Win32::Graphics::Gdi::InvalidateRect;

pub(super) const TIMER: usize = 0x4F5B;

pub(super) enum Pending {
    Refresh(RasterRefreshPlan),
    Strip(StripPlan),
    Reframe(ReframePlan),
}

impl Pending {
    fn compute_atomic(self, cancel: &AtomicBool) -> Result<Self, BlurError> {
        match self {
            Self::Refresh(plan) => plan.compute_atomic(cancel).map(Self::Refresh),
            Self::Strip(plan) => plan.compute_atomic(cancel).map(Self::Strip),
            Self::Reframe(plan) => plan.compute_atomic(cancel).map(Self::Reframe),
        }
    }
}

pub(super) struct Job {
    _permit: Permit<'static>,
    cancel: Arc<AtomicBool>,
    worker: Option<otter_core::unwind::JoinHandle<Result<Pending, BlurError>>>,
}

impl Job {
    #[cfg(test)]
    fn start(plan: Pending) -> std::io::Result<Self> {
        Self::start_waking(plan, None)
    }
    fn start_waking(plan: Pending, wake: Option<isize>) -> std::io::Result<Self> {
        let permit = Permit::acquire()
            .ok_or_else(|| std::io::Error::other("Raster edit worker limit reached"))?;
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let worker = otter_core::unwind::spawn_typed("otter-crop", move || {
            let out = plan.compute_atomic(&signal);
            if let Some(raw) = wake.filter(|_| !signal.load(Ordering::Acquire)) {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(raw as *mut _)),
                        WM_TIMER,
                        WPARAM(TIMER),
                        LPARAM(0),
                    );
                }
            }
            out
        })?;
        Ok(Self {
            _permit: permit,
            cancel,
            worker: Some(worker),
        })
    }
    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    pub(super) fn is_finished(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(otter_core::unwind::JoinHandle::is_finished)
    }
}

#[cfg(test)]
pub(super) fn gated_job(
    release: std::sync::mpsc::Receiver<()>,
    returned: std::sync::mpsc::Sender<bool>,
) -> Job {
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    Job {
        _permit: Permit::acquire().unwrap(),
        cancel,
        worker: Some(otter_core::unwind::spawn_typed_unnamed(move || {
            let _ = release.recv_timeout(std::time::Duration::from_secs(5));
            returned.send(signal.load(Ordering::Acquire)).unwrap();
            Err(BlurError::Cancelled)
        })),
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn stage_pending(canvas: &mut Canvas, pending: Pending, async_effect: bool, tag: &str) {
    if async_effect {
        canvas.crop_pending = Some(pending);
        return;
    }
    match pending.compute_atomic(&crate::blur::NEVER_CANCEL) {
        Ok(ready) => {
            if let Err(error) = accept(canvas, ready) {
                eprintln!("{tag}: {error:?}");
            }
        }
        Err(error) => eprintln!("{tag}: {error:?}"),
    }
}

pub(super) fn prepare(canvas: &mut Canvas, selection: Option<Rect>) {
    match canvas.editor.prepare_crop_refresh(selection) {
        Ok(Some(p)) => {
            let fx = p.requires_effect_compute();
            stage_pending(canvas, Pending::Refresh(p), fx, "native-crop");
        }
        Ok(None) => {}
        Err(error) => eprintln!("native-crop: {error:?}; document unchanged"),
    }
}

pub(super) fn prepare_strip(canvas: &mut Canvas, op: StripOp) {
    match canvas.editor.prepare_strip(op) {
        Ok(Some(p)) => {
            let fx = p.requires_effect_compute();
            stage_pending(canvas, Pending::Strip(p), fx, "native-strip");
        }
        Ok(None) => {}
        Err(error) => eprintln!("native-strip: {error:?}; document unchanged"),
    }
}

pub(super) fn prepare_reframe(canvas: &mut Canvas, rect: IntRect, fill: StripFill) {
    match canvas.editor.prepare_reframe(rect, fill) {
        Ok(Some(p)) => {
            let fx = p.requires_effect_compute();
            stage_pending(canvas, Pending::Reframe(p), fx, "native-reframe");
        }
        Ok(None) => {}
        Err(error) => eprintln!("native-reframe: {error:?}; document unchanged"),
    }
}

fn accept(canvas: &mut Canvas, plan: Pending) -> Result<bool, crate::editor::EditError> {
    accept_with_delta(canvas, plan).map(|r| r.is_some())
}

fn accept_with_delta(
    canvas: &mut Canvas,
    plan: Pending,
) -> Result<Option<Option<(i32, i32)>>, crate::editor::EditError> {
    if canvas.selection_drag.is_some()
        || canvas.marquee.is_some()
        || canvas.path_drag.is_some()
        || canvas.erase_gesture.is_some()
    {
        return Ok(None);
    }
    let (changed, delta) = match plan {
        Pending::Refresh(plan) => (canvas.editor.commit_raster_refresh(plan)?, None),
        Pending::Strip(plan) => (canvas.editor.commit_strip(plan)?, None),
        Pending::Reframe(plan) => {
            let d = plan.origin_delta();
            (canvas.editor.commit_reframe(plan)?, Some(d))
        }
    };
    if changed {
        if delta.is_some() {
            canvas.crop_reframe_delta = delta;
        }
        canvas.selected = None;
        canvas.multi_selection = None;
        canvas.sync_raster_source();
        Ok(Some(delta))
    } else {
        Ok(None)
    }
}

pub(super) fn cancel(state: &State) {
    if let Some(job) = state.crop_job.borrow().as_ref() {
        job.cancel();
    }
}

pub(super) unsafe fn submit(hwnd: HWND, state: &State) {
    let Some(plan) = state.canvas.borrow_mut().crop_pending.take() else {
        return;
    };
    if state.crop_job.borrow().is_some()
        || state.erase_job.borrow().is_busy()
        || state.resize_job.borrow().is_busy()
        || state.flip_job.borrow().is_busy()
        || state.rasterize_job.borrow().is_some()
    {
        return;
    }
    if let Err(error) = submit_with(
        state,
        plan,
        Some(hwnd.0 as isize),
        || SetTimer(Some(hwnd), TIMER, 10, None) != 0,
        || {
            let _ = KillTimer(Some(hwnd), TIMER);
        },
    ) {
        report(hwnd, &error);
    }
}

fn submit_with(
    state: &State,
    plan: Pending,
    wake: Option<isize>,
    reserve_timer: impl FnOnce() -> bool,
    cancel_timer: impl FnOnce(),
) -> Result<(), String> {
    if !reserve_timer() {
        return Err("Cannot schedule crop result".into());
    }
    state.blur_job.borrow_mut().cancel();
    match Job::start_waking(plan, wake) {
        Ok(job) => *state.crop_job.borrow_mut() = Some(job),
        Err(error) => {
            cancel_timer();
            return Err(error.to_string());
        }
    }
    Ok(())
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    if !state
        .crop_job
        .borrow()
        .as_ref()
        .is_some_and(Job::is_finished)
    {
        return;
    }
    let mut job = state.crop_job.borrow_mut().take().unwrap();
    let result = job.worker.take().unwrap().join();
    let _ = KillTimer(Some(hwnd), TIMER);
    if job.cancel.load(Ordering::Acquire) {
        return;
    }
    match result {
        Ok(Ok(plan)) => {
            let accepted = accept_with_delta(&mut state.canvas.borrow_mut(), plan);
            match accepted {
                Ok(Some(delta)) => {
                    let sync_res = match delta {
                        Some(d) => super::crop_window::sync_reframed(hwnd, state, d),
                        None => super::crop_window::sync(hwnd, state),
                    };
                    if let Err(error) =
                        sync_res.and_then(|_| super::hit_region::update(hwnd, state))
                    {
                        *state.error.borrow_mut() = Some(error);
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                Ok(None) => {}
                Err(error) => report(hwnd, &format!("{error:?}")),
            }
        }
        Ok(Err(BlurError::Cancelled)) => {}
        Ok(Err(error)) => report(hwnd, &format!("{error:?}")),
        Err(_) => report(hwnd, "Crop worker failed"),
    }
}

unsafe fn report(hwnd: HWND, error: &str) {
    crate::desktop::modal_message::show(
        Some(hwnd),
        &HSTRING::from(crate::ui_text::format(
            "action-crop-failed",
            &[("error", error.to_string().into())],
        )),
        w!("Otter"),
        MB_OK | MB_ICONERROR,
    );
}

#[cfg(test)]
mod scene_preview_tests {
    use super::*;
    use crate::{
        desktop::{
            crop_input::{preview_source, thumbnail},
            edit_properties::crop::Mode,
            image::Image,
        },
        editor::Tool,
        viewport::Point,
    };
    fn protected_canvas(width: u32, height: u32) -> Canvas {
        let mut c = Canvas::new(Some(Image {
            width,
            height,
            pixels: [20, 40, 80, 255].repeat((width * height) as usize).into(),
        }))
        .unwrap();
        c.editor.set_style(
            c.editor
                .style()
                .with_solid_mask(Some(crate::stroke_style::Color(255, 255, 255))),
        );
        c
    }
    #[test]
    fn bounded_scene_cache_contains_protection_and_lens_and_reuses_pixels_for_alt() {
        let mut c = protected_canvas(64, 48);
        c.editor
            .begin(Tool::Mosaic, Point { x: 8.0, y: 8.0 })
            .unwrap();
        c.editor.mark_effect_rect().unwrap();
        c.editor.extend(Point { x: 32.0, y: 32.0 }).unwrap();
        assert!(c.editor.commit());
        c.editor
            .begin(Tool::Magnifier, Point { x: 36.0, y: 8.0 })
            .unwrap();
        c.editor.extend(Point { x: 56.0, y: 28.0 }).unwrap();
        assert!(c.editor.commit());
        c.editor
            .move_lens_handle(1, 0, Point { x: 20.0, y: 20.0 })
            .unwrap();
        c.viewport = crate::viewport::Viewport {
            origin: Point::default(),
            scale: 1.0,
        };
        c.crop_mode = true;
        c.crop_strip.mode = Mode::StripCut;
        assert!(c.begin_crop(Point { x: 20.0, y: 5.0 }));
        assert!(c.move_crop(Point { x: 20.0, y: 15.0 }));
        let view = c.editor.strip_view().unwrap();
        let (_, first) = unsafe { preview_source(&c, view).unwrap() };
        assert!(first.width <= 720 && first.height <= 1120);
        let at = |x, y| {
            &first.pixels
                [((y * first.width + x) * 4) as usize..((y * first.width + x) * 4 + 4) as usize]
        };
        assert_eq!(at(20, 20), &[255; 4]);
        assert_eq!(
            at(46, 18),
            &[255; 4],
            "lens must sample the protected lower pass"
        );
        let alt = !c.crop_drag.as_ref().unwrap().alt;
        assert!(c.set_crop_alt(alt));
        let (_, next) = unsafe { preview_source(&c, view).unwrap() };
        assert!(first.pixels.same_storage(&next.pixels));
        c.cancel_gesture();
        assert!(c.crop_drag.is_none());
    }
    #[test]
    fn narrow_thumbnail_keeps_redaction_aligned_to_both_raster_axes() {
        let mut c = protected_canvas(1, 10000);
        c.editor
            .begin(Tool::Mosaic, Point { x: 0.0, y: 1000.0 })
            .unwrap();
        c.editor.mark_effect_rect().unwrap();
        c.editor.extend(Point { x: 1.0, y: 9000.0 }).unwrap();
        assert!(c.editor.commit());
        let image = unsafe { thumbnail(&c).unwrap() };
        assert_eq!((image.width, image.height), (1, 1120));
        assert_eq!(&image.pixels[560 * 4..561 * 4], &[255; 4]);
        assert_eq!(&image.pixels[40..44], &[20, 40, 80, 255]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{editor::Tool, viewport::Point};
    fn canvas() -> Canvas {
        let mut canvas = Canvas::new(Some(crate::desktop::image::Image {
            width: 16,
            height: 16,
            pixels: vec![0; 1024].into(),
        }))
        .unwrap();
        canvas.editor = crate::editor::Editor::with_layers(crate::erase_layers::Layers {
            annotation_size: None,
            size: (16, 16),
            base: vec![0; 1024].into(),
            annotations: Some([0, 0, 128, 128].repeat(256).into()),
        })
        .unwrap();
        canvas
            .editor
            .begin_blur(
                Point { x: 10.0, y: 6.0 },
                crate::blur_image::BlurImage::with_strength(16, 16, vec![0; 1024].into(), 2.4)
                    .unwrap(),
            )
            .unwrap();
        canvas.editor.commit();
        canvas.select_tool(Tool::Select);
        canvas.viewport = crate::viewport::Viewport {
            origin: Point::default(),
            scale: 1.0,
        };
        canvas.crop_mode = true;
        canvas
    }
    fn finish(mut job: Job) -> Pending {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !job.worker.as_ref().unwrap().is_finished() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        job.worker.take().unwrap().join().unwrap().unwrap()
    }
    #[test]
    fn failed_timer_reservation_keeps_crop_worker_unstarted_and_view_unchanged() {
        let mut canvas = canvas();
        prepare(
            &mut canvas,
            Some(Rect {
                x: 2.0,
                y: 2.0,
                width: 8.0,
                height: 8.0,
            }),
        );
        let state = State::new(None, false).unwrap();
        let plan = canvas.crop_pending.take().unwrap();
        let revision = canvas.editor.revision();
        let error = submit_with(&state, plan, None, || false, || panic!("no timer reserved"));
        assert_eq!(error.unwrap_err(), "Cannot schedule crop result");
        assert!(state.crop_job.borrow().is_none());
        assert_eq!(canvas.editor.revision(), revision);
        assert!(canvas.editor.crop_view().is_none());
    }
    #[test]
    fn pointer_crop_and_reset_wait_for_worker_then_commit_view_and_effect() {
        let mut canvas = canvas();
        let old = canvas.editor.elements()[0].blur.as_ref().unwrap().clone();
        let revision = canvas.editor.revision();
        assert!(canvas.pointer_down(Point { x: 8.0, y: 4.0 }));
        assert!(canvas.pointer_up(Point { x: 16.0, y: 12.0 }));
        assert!(canvas.editor.crop_view().is_none());
        assert_eq!(canvas.editor.revision(), revision);
        let job = Job::start(canvas.crop_pending.take().unwrap()).unwrap();
        assert!(accept(&mut canvas, finish(job)).unwrap());
        let crop = canvas.editor.crop_view();
        assert!(crop.is_some());
        assert_eq!(canvas.editor.revision(), revision + 1);
        let cropped = canvas.editor.elements()[0].blur.as_ref().unwrap().clone();
        assert!(!cropped.pixels().same_storage(old.pixels()));
        prepare(&mut canvas, None);
        assert_eq!(canvas.editor.crop_view(), crop);
        let job = Job::start(canvas.crop_pending.take().unwrap()).unwrap();
        assert!(accept(&mut canvas, finish(job)).unwrap());
        assert!(canvas.editor.crop_view().is_none());
        assert!(canvas.editor.undo());
        assert_eq!(canvas.editor.crop_view(), crop);
        assert!(canvas.editor.elements()[0]
            .blur
            .as_ref()
            .unwrap()
            .pixels()
            .same_storage(cropped.pixels()));
        assert!(canvas.editor.undo());
        assert!(canvas.editor.crop_view().is_none());
        assert!(canvas.editor.elements()[0]
            .blur
            .as_ref()
            .unwrap()
            .pixels()
            .same_storage(old.pixels()));
    }
    #[test]
    fn stale_crop_worker_and_dropped_worker_do_not_change_document() {
        let mut canvas = canvas();
        let rect = Rect {
            x: 2.0,
            y: 2.0,
            width: 8.0,
            height: 8.0,
        };
        prepare(&mut canvas, Some(rect));
        let job = Job::start(canvas.crop_pending.take().unwrap()).unwrap();
        assert!(canvas.editor.undo());
        assert!(!accept(&mut canvas, finish(job)).unwrap());
        assert!(canvas.editor.crop_view().is_none());
        assert!(canvas.editor.redo());
        prepare(&mut canvas, Some(rect));
        let revision = canvas.editor.revision();
        drop(Job::start(canvas.crop_pending.take().unwrap()).unwrap());
        assert_eq!(canvas.editor.revision(), revision);
        assert!(canvas.editor.crop_view().is_none());
    }
}
