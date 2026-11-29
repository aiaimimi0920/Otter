//! A modal owns one immutable source, one running encoder and one latest request.
//! Cancelled encoders never touch windows or files; the permit lives until worker exit.
use crate::desktop::export::codec::{Format, Source};
use crate::pixels::Pixels;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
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
type Candidate = (Pixels, Option<Image>);
pub(super) struct Preview {
    source: Arc<Source>,
    pub desired: Format,
    mark: Option<(crate::desktop::export::watermark::Settings, Option<String>)>,
    wrapper: Option<crate::desktop::export::source_resolution::beautify::Settings>,
    job: Option<(
        Format,
        Arc<AtomicBool>,
        JoinHandle<Result<Candidate, String>>,
    )>,
    pub result: Option<Result<Pixels, String>>,
    pub thumbnail: Option<Image>,
}
impl Preview {
    pub fn new(source: Source) -> Self {
        Self {
            source: Arc::new(source),
            desired: Format::Png,
            mark: None,
            wrapper: None,
            job: None,
            result: None,
            thumbnail: None,
        }
    }
    pub fn request(&mut self, next: Format) {
        if self.desired != next {
            self.desired = next;
            self.invalidate();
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
        self.result = None;
        self.thumbnail = None;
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
            .enabled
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
            if self.desired == fmt && !stop.load(Ordering::Acquire) {
                self.result = Some(value.map(|(bytes, image)| {
                    self.thumbnail = image;
                    bytes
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
            let source = self.source.clone();
            let fmt = self.desired;
            let wrapper = self.wrapper;
            let mark = self.mark.clone();
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            match std::thread::Builder::new()
                .name("otter-export-preview".into())
                .spawn(move || {
                    let _slot = slot;
                    let _permit = permit;
                    let mut image = None;
                    source
                        .encode_wrapped(
                            fmt,
                            wrapper.as_ref(),
                            mark.as_ref().map(|(s, a)| (s, a.as_deref())),
                            &flag,
                            |wic, bitmap| {
                                if wrapper.is_some() || mark.is_some() {
                                    let scaled =
                                        crate::desktop::drag_preview::prepare(wic, bitmap)?;
                                    image = Some(
                                        crate::desktop::thumbnail_display::prepare(Image {
                                            width: scaled.width,
                                            height: scaled.height,
                                            pixels: scaled.pixels,
                                        })
                                        .map_err(|e| {
                                            windows::core::Error::new(
                                                windows::Win32::Foundation::E_FAIL,
                                                format!("Export preview: {e:?}"),
                                            )
                                        })?,
                                    );
                                }
                                Ok(())
                            },
                        )
                        .map(|bytes| (bytes, image))
                        .map_err(|e| e.to_string())
                }) {
                Ok(job) => self.job = Some((fmt, stop, job)),
                Err(e) => self.result = Some(Err(e.to_string())),
            }
        }
        self.job.is_some()
    }

    pub fn settle(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while self.poll() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
#[path = "export_preview_tests.rs"]
mod tests;
impl Drop for Preview {
    fn drop(&mut self) {
        if let Some((_, stop, _)) = &self.job {
            stop.store(true, Ordering::Release);
        }
    }
}
