//! A modal owns one immutable source, one running encoder and one latest request.
//! Cancelled encoders never touch windows or files; the permit lives until worker exit.
use crate::desktop::export::codec::{Format, Source};
use crate::desktop::export::preview_surface::{lens, Cache, Draft};
use crate::desktop::export::watermark::Clock;
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

// A closed modal can outlive its worker's cancellation point inside a codec.
// Keep ownership with the thread, not the dialog; a new modal waits without
// consuming another general output permit or displaying the previous result.
static ENCODING: AtomicBool = AtomicBool::new(false);
struct Slot;
impl Slot {
    fn acquire() -> Option<Self> {
        ENCODING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        ENCODING.store(false, Ordering::Release);
    }
}

type Image = crate::desktop::image::Image;
type Candidate = (Image, Option<lens::Outcome>, Option<u64>);
pub(super) struct Preview {
    source: Arc<Source>,
    cache: Arc<Cache>,
    clock: Arc<Clock>,
    pub desired: Format,
    mark: Option<(crate::desktop::export::watermark::Settings, Option<String>)>,
    wrapper: Option<crate::desktop::export::source_resolution::beautify::Settings>,
    job: Option<(
        Format,
        Arc<AtomicBool>,
        JoinHandle<Result<Candidate, String>>,
    )>,
    pub result: Option<Result<(), String>>,
    pub thumbnail: Option<Image>,
    pub estimated_bytes: Option<u64>,
    diagnostic_enabled: bool,
    pub diagnostic: Option<lens::Outcome>,
}
impl Preview {
    pub fn zoom(&mut self, request: Option<crate::desktop::export::zoom::Request>) {
        if self.source.style.zoom == request {
            return;
        }
        self.invalidate();
        let mut style = self.source.style.clone();
        style.zoom = request;
        self.source = Arc::new(Source {
            image: self.source.image.clone(),
            editor: self.source.editor.export_snapshot(),
            style,
            opacity: self.source.opacity,
        });
        self.cache = Default::default();
    }
    pub fn before(&self) -> Option<&Image> {
        self.cache.before()
    }

    pub fn extent(&self) -> Option<(u32, u32)> {
        let full = self
            .source
            .style
            .zoom
            .map(|r| r.snapshot.display_size)
            .or_else(|| self.cache.extent())
            .or_else(|| {
                crate::desktop::export::dimensions(&self.source.image, Some(&self.source.editor))
                    .ok()
            })?;
        match self.wrapper {
            Some(wrapper) => otter_core::beautify_layout::Canvas::fit(
                full,
                wrapper.padding,
                wrapper.header.height(),
                wrapper.ratio,
            )
            .map(|canvas| (canvas.width, canvas.height)),
            None => Some(full),
        }
    }
    /// The nested editor has independent style choices but the same source,
    /// flattened thumbnail cache and watermark instant as the final export.
    pub fn fork(&self) -> Self {
        Self {
            source: self.source.clone(),
            cache: self.cache.clone(),
            clock: self.clock.clone(),
            desired: self.desired,
            mark: self.mark.clone(),
            wrapper: self.wrapper,
            job: None,
            result: None,
            thumbnail: None,
            estimated_bytes: None,
            diagnostic_enabled: false,
            diagnostic: None,
        }
    }
    pub fn new(source: Source) -> Self {
        Self {
            source: Arc::new(source),
            cache: Default::default(),
            clock: Default::default(),
            desired: Format::Png,
            mark: None,
            wrapper: None,
            job: None,
            result: None,
            thumbnail: None,
            estimated_bytes: None,
            diagnostic_enabled: false,
            diagnostic: None,
        }
    }
    pub fn enable_diagnostic(&mut self) {
        if !self.diagnostic_enabled {
            self.diagnostic_enabled = true;
            self.invalidate();
        }
    }
    pub fn request(&mut self, next: Format) {
        if self.desired != next {
            // The thumbnail is an effects proxy. Only JPEG's white matte
            // changes its pixels; quality still belongs to the final encoder.
            if self.source.style.zoom.is_some()
                || self.diagnostic_enabled
                || self.desired.white_matte() != next.white_matte()
                || matches!(self.result, Some(Err(_)))
            {
                self.invalidate();
            }
            self.desired = next;
        }
    }
    pub fn wrap(
        &mut self,
        next: Option<crate::desktop::export::source_resolution::beautify::Settings>,
    ) {
        if self.wrapper != next {
            self.wrapper = next;
            self.invalidate();
        }
    }
    fn invalidate(&mut self) {
        self.estimated_bytes = None;
        self.result = None;
        self.thumbnail = None;
        self.diagnostic = None;
        if let Some((_, stop, _)) = &self.job {
            stop.store(true, Ordering::Release);
        }
    }
    pub fn mark(
        &mut self,
        settings: &crate::desktop::export::watermark::Settings,
        resolve: &dyn Fn() -> Option<String>,
    ) {
        let next = settings
            .has_any()
            .then(|| (settings.clone(), settings.app(resolve)));
        if self.mark != next {
            self.mark = next;
            self.invalidate();
        }
    }
    /// No waiting in the modal loop. A request superseded and then reinstated
    /// still starts a fresh job: its cancelled predecessor cannot publish.
    pub fn poll(&mut self) -> bool {
        if self
            .job
            .as_ref()
            .is_some_and(|(_, _, job)| job.is_finished())
        {
            let (fmt, stop, job) = self.job.take().unwrap();
            let value = job
                .join()
                .unwrap_or_else(|_| Err("Image encoder stopped".into()));
            if self.desired.white_matte() == fmt.white_matte() && !stop.load(Ordering::Acquire) {
                self.result = Some(value.map(|(image, diagnostic, estimated_bytes)| {
                    self.thumbnail = Some(image);
                    self.diagnostic = diagnostic;
                    self.estimated_bytes = estimated_bytes;
                }));
            }
        }
        if self.job.is_none() && self.result.is_none() {
            let Some(slot) = Slot::acquire() else {
                return true;
            };
            let permit = crate::edit_worker_budget::Permit::acquire_output();
            let Some(permit) = permit else {
                self.result = Some(Err("Output workers busy".into()));
                return false;
            };
            let draft = self.draft();
            let cache = self.cache.clone();
            let fmt = self.desired;
            let diagnostic = self.diagnostic_enabled;
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            match spawn_typed("otter-export-preview", move || {
                #[cfg(test)]
                let started = std::time::Instant::now();
                let _slot = slot;
                let _permit = permit;
                let (image, diagnostic) = cache
                    .render(&draft, diagnostic, &flag)
                    .map_err(|e| e.to_string())?;
                let estimate = draft.estimate(&image, &flag).map_err(|e| e.to_string())?;
                #[cfg(test)]
                if std::env::var_os("OTTER_NATIVE_SMOKE_TIMING").is_some() {
                    eprintln!("preview {:?}", started.elapsed());
                }

                Ok((image, diagnostic, estimate))
            }) {
                Ok(job) => self.job = Some((fmt, stop, job)),
                Err(e) => self.result = Some(Err(e.to_string())),
            }
        }
        self.job.is_some()
    }

    pub fn draft(&self) -> Draft {
        Draft {
            source: self.source.clone(),
            format: self.desired,
            wrapper: self.wrapper,
            mark: self.mark.clone(),
            clock: self.clock.clone(),
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "export_preview_tests.rs"]
mod tests;
impl Drop for Preview {
    fn drop(&mut self) {
        if let Some((_, stop, _)) = &self.job {
            stop.store(true, Ordering::Release);
        }
    }
}
