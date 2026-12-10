//! One worker thread and one pending request; new requests cancel old computation, and stale results are never delivered.
//! Host polling checks completion only; Drop cancels before joining and never leaves computation threads behind.
use crate::{
    blur::{BlurError, Region},
    edit_worker_budget::Permit,
    erase_layers::Layers,
    pixels::Pixels,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    thread::{self, JoinHandle},
};

#[derive(Clone)]
pub struct Request {
    /// Generation evidence round-trips unchanged through workers; hosts must validate before commit.
    pub stamp: crate::editor::DocumentStamp,
    /// None prepares subsequent strokes; Some updates the specified index, with hosts still validating revision/selection.
    pub target: Option<usize>,
    pub annotation_frame: Option<crate::crop_geometry::Rect>,
    pub base_projection: Option<crate::image_projection::Projection>,
    pub source: Layers,
    pub size: (u32, u32),
    pub area: Region,
    pub sigma: f32,
    /// Host document revision; committing results also requires source.same_storage validation.
    pub revision: u64,
}
pub struct Completed {
    pub request: Request,
    pub result: Result<Pixels, JobError>,
}
#[derive(Debug)]
pub enum JobError {
    Busy,
    Compute(BlurError),
    Spawn(std::io::Error),
    WorkerFailed,
}
struct Running {
    permit: Permit<'static>,
    request: Request,
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<()>,
    receiver: Receiver<Result<Pixels, BlurError>>,
}
#[derive(Default)]
pub struct Job {
    running: Option<Running>,
    pending: Option<(Request, bool)>,
}

impl Job {
    #[cfg(any(test, feature = "test-support"))]
    pub fn gated(request: Request, gate: crate::edit_worker_budget::test_gate::Gate) -> Self {
        let permit = Permit::acquire().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        let handle = thread::spawn(move || {
            gate.wait(&signal);
            let _ = sender.send(Err(BlurError::Cancelled));
        });
        Self {
            running: Some(Running {
                permit,
                request,
                cancel,
                handle,
                receiver,
            }),
            pending: None,
        }
    }

    pub fn current_request(&self) -> Option<&Request> {
        self.pending
            .as_ref()
            .map(|(request, _)| request)
            .or_else(|| {
                self.running
                    .as_ref()
                    .filter(|r| !r.cancel.load(Ordering::Acquire))
                    .map(|r| &r.request)
            })
    }
    pub fn is_current(&self, source: &Layers, revision: u64) -> bool {
        self.current_request().is_some_and(|request| {
            request.revision == revision && request.source.same_storage(source)
        })
    }
    pub fn is_busy(&self) -> bool {
        self.running.is_some() || self.pending.is_some()
    }
    /// Requests do not copy source pixels; replacing pending immediately releases its snapshot references.
    pub fn request(&mut self, request: Request) -> Result<(), JobError> {
        self.enqueue(request, false)
    }
    pub fn request_spotlight(&mut self, request: Request) -> Result<(), JobError> {
        self.enqueue(request, true)
    }
    fn enqueue(&mut self, request: Request, spotlight: bool) -> Result<(), JobError> {
        if let Some(running) = &self.running {
            running.cancel.store(true, Ordering::Release);
            self.pending = Some((request, spotlight));
            Ok(())
        } else {
            self.start(request, spotlight, Permit::acquire().ok_or(JobError::Busy)?)
        }
    }
    fn start(
        &mut self,
        request: Request,
        spotlight: bool,
        permit: Permit<'static>,
    ) -> Result<(), JobError> {
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let work = request.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .name("otter-blur".into())
            .spawn(move || {
                // Composition and convolution share one cancellable worker; UI holds shared snapshots only.
                let cancelled = || worker_cancel.load(Ordering::Acquire);
                let result = if work.size != work.source.size {
                    Err(BlurError::InvalidInput)
                } else {
                    crate::raster_source::compose_in_frames(
                        &work.source,
                        work.base_projection,
                        work.annotation_frame,
                        cancelled,
                    )
                    .and_then(|source| {
                        use crate::blur_image::BlurImage;
                        if spotlight {
                            BlurImage::prepare_spotlight(
                                &source,
                                work.size,
                                work.sigma,
                                work.base_projection,
                                cancelled,
                            )
                        } else {
                            BlurImage::prepare(
                                &source,
                                work.size,
                                work.area,
                                work.sigma,
                                work.base_projection,
                                cancelled,
                            )
                        }
                        .map(|image| image.pixels().clone())
                    })
                };
                let _ = sender.send(result);
            })
            .map_err(JobError::Spawn)?;
        self.running = Some(Running {
            permit,
            request,
            cancel,
            handle,
            receiver,
        });
        Ok(())
    }
    pub fn cancel(&mut self) {
        self.pending = None;
        if let Some(running) = &self.running {
            running.cancel.store(true, Ordering::Release);
        }
    }
    /// Never wait for unfinished threads. New computation starts only after the old thread actually exits.
    pub fn poll(&mut self) -> Option<Completed> {
        if !self
            .running
            .as_ref()
            .is_some_and(|running| running.handle.is_finished())
        {
            return None;
        }
        let running = self.running.take().unwrap();
        let obsolete = running.cancel.load(Ordering::Acquire);
        let joined = running.handle.join();
        let result = match (joined, running.receiver.try_recv()) {
            (Ok(()), Ok(result)) => result.map_err(JobError::Compute),
            _ => Err(JobError::WorkerFailed),
        };
        if let Some((next, spotlight)) = self.pending.take() {
            // Release old results/source images before starting, preventing useless snapshots from consuming new requests' pixel budgets.
            drop(result);
            drop(running.request);
            let request = next.clone();
            if let Err(error) = self.start(next, spotlight, running.permit) {
                return Some(Completed {
                    request,
                    result: Err(error),
                });
            }
            return None;
        }
        if obsolete {
            None
        } else {
            Some(Completed {
                request: running.request,
                result,
            })
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(running) = self.running.take() {
            let _ = running.handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(revision: u64) -> Request {
        Request {
            stamp: crate::editor::Editor::default().document_stamp(),
            target: None,
            annotation_frame: None,
            base_projection: None,
            source: Layers {
                annotation_size: None,
                size: (32, 32),
                base: vec![255; 32 * 32 * 4].into(),
                annotations: None,
            },
            size: (32, 32),
            area: Region {
                x: 0,
                y: 0,
                width: 32,
                height: 32,
            },
            sigma: 2.0,
            revision,
        }
    }
    fn drain(job: &mut Job) -> Vec<Completed> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut results = Vec::new();
        while job.is_busy() {
            if let Some(result) = job.poll() {
                results.push(result);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "blur worker did not finish"
            );
            thread::sleep(std::time::Duration::from_millis(1));
        }
        results
    }
    #[test]
    fn latest_request_wins_and_obsolete_source_is_released() {
        let mut job = Job::default();
        let first = request(1);
        let old_source = first.source.base.downgrade();
        job.request(first).unwrap();
        let replaced = request(2);
        let replaced_source = replaced.source.base.downgrade();
        job.request(replaced).unwrap();
        let latest = request(3);
        let expected = latest.source.clone();
        job.request(latest).unwrap();
        assert!(replaced_source.upgrade().is_none());
        let mut results = drain(&mut job);
        assert_eq!(results.len(), 1);
        let result = results.pop().unwrap();
        assert_eq!(result.request.revision, 3);
        assert!(result.request.source.same_storage(&expected));
        assert!(result.result.is_ok());
        assert!(old_source.upgrade().is_none());
    }
    #[test]
    fn cancellation_drops_pending_and_does_not_publish_completed_old_work() {
        let mut job = Job::default();
        job.request(request(1)).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !job.running.as_ref().unwrap().handle.is_finished() {
            assert!(std::time::Instant::now() < deadline);
            thread::yield_now();
        }
        let pending = request(2);
        let source = pending.source.base.downgrade();
        job.request(pending).unwrap();
        assert!(source.upgrade().is_some());
        job.cancel();
        assert!(source.upgrade().is_none());
        assert!(drain(&mut job).is_empty());
        job.request(request(3)).unwrap();
        let mut results = drain(&mut job);
        assert_eq!(results.len(), 1);
        let completed = results.pop().unwrap();
        assert_eq!(completed.request.revision, 3);
        completed.result.unwrap();
    }
    #[test]
    fn drop_joins_worker_and_releases_all_source_references() {
        let mut job = Job::default();
        let first = request(1);
        let weak = first.source.base.downgrade();
        job.request(first).unwrap();
        drop(job);
        assert!(weak.upgrade().is_none());
    }
    #[test]
    fn worker_composes_raster_annotations_and_checks_both_source_identities() {
        let mut work = request(7);
        work.source.base = [0, 0, 255, 255].repeat(32 * 32).into();
        work.source.annotations = Some([255, 0, 0, 255].repeat(32 * 32).into());
        let source = work.source.clone();
        let expected = crate::blur::region_precise(
            source.annotations.as_ref().unwrap(),
            work.size,
            work.area,
            work.sigma,
            || false,
        )
        .unwrap();
        let overlay = source.annotations.as_ref().unwrap().downgrade();
        let mut job = Job::default();
        job.request(work).unwrap();
        assert!(job.is_current(&source, 7));
        let mut changed = source.clone();
        changed.annotations = Some([255, 0, 0, 255].repeat(32 * 32).into());
        assert!(!job.is_current(&changed, 7));
        assert!(!job.is_current(&source, 8));
        let results = drain(&mut job);
        let result = results[0].result.as_ref().unwrap();
        assert_eq!(&result[..], &expected[..]);
        assert_eq!(
            &result[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4],
            &[255, 0, 0, 255]
        );
        assert_eq!(&source.base[..4], &[0, 0, 255, 255]);
        drop(results);
        drop(source);
        assert!(overlay.upgrade().is_none());
    }

    #[test]
    fn invalid_request_is_reported_and_next_request_still_runs() {
        let mut job = Job::default();
        let mut invalid = request(1);
        invalid.sigma = 0.0;
        job.request(invalid).unwrap();
        let results = drain(&mut job);
        assert!(matches!(
            results[0].result,
            Err(JobError::Compute(BlurError::InvalidInput))
        ));
        job.request(request(2)).unwrap();
        assert!(drain(&mut job)[0].result.is_ok());
    }
}
