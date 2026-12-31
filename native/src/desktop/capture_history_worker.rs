//! One application-history background slot; serialize loading/thumbnails/vector sidecars/saving/OCR indexing, keep no idle thread, and join all tasks on exit.
use crate::capture_history::{self as history, store::Store, Data};
use crate::desktop::capture_history_ui::{previews, Capture, Shared, VectorSync, View};
use crate::display_language::DisplayLanguage;
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
};

const MIN_OCR_EDGE: u32 = 8;

struct OcrJob {
    key: Arc<()>,
    root: Option<PathBuf>,
    digest: Option<String>,
    pending: Option<crate::pixels::Pixels>,
    fallback: String,
    prefer_zh: bool,
    cancel: Arc<AtomicBool>,
}

impl OcrJob {
    fn run(self) -> Output {
        if self.cancel.load(Ordering::Acquire) {
            return Output::OcrIndexed {
                key: self.key,
                text: None,
                no_language_pack: false,
            };
        }
        let image = history::originals::raw_png(
            self.root.as_deref(),
            self.digest.as_deref(),
            self.pending.as_ref(),
        )
        .and_then(|bytes| history::originals::decode_png(&bytes).ok())
        .or_else(|| {
            // Drop STA Apartment before native_ocr initializes WinRT MTA on this worker thread.
            let _com = crate::desktop::Apartment::new().ok()?;
            history::image::decode_preview(&self.fallback)
                .ok()
                .map(|preview| preview.image)
        });
        let Some(image) = image else {
            return Output::OcrIndexed {
                key: self.key,
                text: None,
                no_language_pack: false,
            };
        };
        match otter_media::native_ocr::recognize(
            image.width,
            image.height,
            &image.pixels,
            self.prefer_zh,
            &self.cancel,
        ) {
            Ok(doc) => Output::OcrIndexed {
                key: self.key,
                text: history::normalize_ocr_snippet(&doc.full_text),
                no_language_pack: false,
            },
            Err(otter_media::native_ocr::NativeOcrError::NoLanguagePack) => Output::OcrIndexed {
                key: self.key,
                text: None,
                no_language_pack: true,
            },
            Err(_) => Output::OcrIndexed {
                key: self.key,
                text: None,
                no_language_pack: false,
            },
        }
    }
}

// Keep one concrete thread entry point without boxing callbacks or adding a queue.
enum Task {
    Load(PathBuf),
    Capture(Capture),
    Vectors(VectorSync),
    Previews(previews::Batch),
    Save(Store, Arc<Data>),
    IndexOcr(OcrJob),
}
impl Task {
    fn is_optional(&self) -> bool {
        matches!(self, Self::Vectors(_) | Self::IndexOcr(_))
    }
    #[inline(never)]
    fn run(self) -> Output {
        match self {
            Self::Load(root) => Output::Loaded(
                crate::desktop::Apartment::new()
                    .map_err(|e| e.to_string())
                    .and_then(|_com| Store::open(&root)),
            ),
            Self::Capture(capture) => Output::Captured(history::image::capture_entry(
                capture.id,
                &capture.image,
                capture.at,
                capture.origin,
                capture.region,
                capture.monitors,
                capture.source_app,
            )),
            Self::Vectors(sync) => {
                let never = AtomicBool::new(false);
                let result = sync
                    .local_text
                    .map(|table| table.history_fields())
                    .transpose()
                    .and_then(|fields| {
                        history::vectors::encode_editor(&sync.editor, fields.as_deref(), &never)
                    })
                    .map(|bytes| {
                        let digest = bytes.as_deref().map(history::originals::digest);
                        (digest, bytes)
                    });
                Output::Vectors {
                    key: sync.key,
                    result,
                    ocr_text: sync.ocr_text,
                }
            }
            Self::Previews(batch) => Output::Previews(batch.decode()),
            Self::Save(mut store, data) => {
                let result = store.save(&data);
                Output::Saved(store, result)
            }
            Self::IndexOcr(job) => job.run(),
        }
    }
}
enum Output {
    Failed,
    Loaded(Result<(Store, Data), String>),
    Captured(Result<history::Screenshot, String>),
    Vectors {
        key: Arc<()>,
        result: Result<(Option<String>, Option<crate::pixels::Pixels>), String>,
        ocr_text: Option<String>,
    },
    Previews(previews::Decoded),
    Saved(Store, Result<history::store::Flushed, String>),
    OcrIndexed {
        key: Arc<()>,
        text: Option<String>,
        no_language_pack: bool,
    },
}
pub(in crate::desktop::application) struct Owner {
    pub view: Shared,
    job: Option<JoinHandle<Output>>,
    store: Option<Store>,
    saved: u64,
    saving: u64,
    failed: bool,
    optional_job: bool,
    preview_failure: Option<previews::Decoded>,
    ocr_tried: Vec<Weak<()>>,
    ocr_disabled: bool,
    ocr_cancel: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    notify: Arc<dyn Fn() + Send + Sync>,
}
impl Owner {
    pub fn new(view: Shared, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            view,
            job: None,
            store: None,
            saved: 0,
            saving: 0,
            failed: false,
            optional_job: false,
            preview_failure: None,
            ocr_tried: Vec::new(),
            ocr_disabled: false,
            ocr_cancel: Default::default(),
            ready: Default::default(),
            notify,
        }
    }
    pub fn install(&mut self, root: Option<PathBuf>) {
        if let Some(root) = root {
            self.start(Task::Load(root));
        }
    }
    /// A previous save can complete after a clear. Only a flush covering this revision counts.
    pub(in crate::desktop::application) fn persisted(&self, revision: u64) -> Option<bool> {
        if self.saved >= revision {
            Some(true)
        } else if self.failed || (self.store.is_none() && self.job.is_none()) {
            Some(false)
        } else {
            None
        }
    }
    fn start(&mut self, task: Task) {
        debug_assert!(self.job.is_none());
        self.optional_job = task.is_optional();
        match &task {
            Task::Capture(c) => self.view.borrow_mut().encoding = Some(c.key.clone()),
            Task::Vectors(v) => self.view.borrow_mut().syncing = Some(v.key.clone()),
            _ => {}
        }
        let notify = self.notify.clone();
        self.ready.store(false, Ordering::Release);
        let ready = self.ready.clone();
        match spawn_typed("otter-history", move || {
            let output = otter_core::unwind::catch_once(|| task.run()).unwrap_or(Output::Failed);
            ready.store(true, Ordering::Release);
            notify();
            output
        }) {
            Ok(job) => self.job = Some(job),
            Err(error) => self.job_failed(error.to_string()),
        }
    }
    fn job_failed(&mut self, error: String) {
        // Optional or codec workers that cannot start/finish must not disable saves or retry every tick.
        self.view.borrow_mut().encoding = None;
        self.view.borrow_mut().syncing = None;
        let optional = std::mem::take(&mut self.optional_job);
        if let Some(decoded) = self.preview_failure.take() {
            self.publish_previews(decoded);
        } else if !optional {
            self.error(error);
        }
    }
    fn publish_previews(&self, decoded: previews::Decoded) {
        let View { previews, data, .. } = &mut *self.view.borrow_mut();
        previews.publish(decoded, data);
    }
    fn error(&mut self, error: String) {
        self.failed = true;
        // Do not log screenshots/colors/file contents; brief status appears only in the history window.
        eprintln!("native-capture-history: operation failed");
        self.view.borrow_mut().status = Some(crate::ui_text::format1(
            "capture-history-save-failed",
            "error",
            error,
        ));
    }
    fn settle(&mut self) {
        let Some(job) = self.job.take() else { return };
        let output = match job.join() {
            Ok(output) => output,
            Err(_) => {
                self.job_failed("History worker failed".into());
                return;
            }
        };
        match output {
            Output::Failed => self.job_failed("History worker failed".into()),
            Output::Loaded(result) => match result {
                Ok((store, mut loaded)) => {
                    let mut view = self.view.borrow_mut();
                    let revision = view.revision;
                    if view.cleared {
                        loaded.screenshots.clear();
                    }
                    view.profile_root = Some(store.root().to_path_buf());
                    loaded.merge_recent(std::sync::Arc::unwrap_or_clone(std::mem::take(
                        &mut view.data,
                    )));
                    view.previews.retain_current(&loaded);
                    view.data = loaded.into();
                    view.changed();
                    self.saved = if revision == 0 { view.revision } else { 0 };
                    self.store = Some(store);
                }
                Err(error) => self.error(error),
            },
            Output::Captured(result) => {
                let mut view = self.view.borrow_mut();
                match (view.encoding.take(), result) {
                    (None, _) => {} // Cleared while the codec owned the old pixels.
                    (Some(key), Ok(mut entry)) => {
                        entry.key = key;
                        view.screenshot(entry);
                    }
                    (Some(_), Err(error)) => {
                        view.status = Some(crate::ui_text::format1(
                            "capture-history-add-failed",
                            "error",
                            error,
                        ));
                    }
                }
            }
            Output::Vectors {
                key,
                result,
                ocr_text,
            } => match result {
                Ok((digest, pending)) => {
                    self.view
                        .borrow_mut()
                        .apply_vectors(&key, digest, pending, ocr_text);
                }
                Err(_) => {
                    if let Some(text) = ocr_text {
                        self.view.borrow_mut().apply_ocr(&key, text);
                    }
                    eprintln!("native-capture-history: vector sidecar encode skipped");
                }
            },
            Output::Previews(decoded) => {
                self.preview_failure = None;
                self.publish_previews(decoded);
            }
            Output::Saved(store, result) => {
                self.store = Some(store);
                match result {
                    Ok(flushed) => {
                        self.saved = self.saving;
                        self.view.borrow_mut().clear_flushed(&flushed);
                    }
                    Err(error) => self.error(error),
                }
            }
            Output::OcrIndexed {
                key,
                text,
                no_language_pack,
            } => {
                if no_language_pack {
                    self.ocr_disabled = true;
                }
                if let Some(text) = text {
                    self.view.borrow_mut().apply_ocr(&key, text);
                }
            }
        }
        self.optional_job = false;
        self.view.borrow_mut().syncing = None;
        crate::desktop::application::save_snapshot::images::prune_dead_cache();
    }
    fn next_ocr_job(&mut self) -> Option<OcrJob> {
        if self.ocr_disabled || self.ocr_cancel.load(Ordering::Acquire) {
            return None;
        }
        self.ocr_tried.retain(|weak| weak.strong_count() > 0);
        let view = self.view.borrow();
        let shot = view.data.screenshots.iter().find(|shot| {
            shot.ocr_text.is_none()
                && (shot.width >= MIN_OCR_EDGE || shot.height >= MIN_OCR_EDGE)
                && !self
                    .ocr_tried
                    .iter()
                    .any(|w| w.ptr_eq(&Arc::downgrade(&shot.key)))
        })?;
        self.ocr_tried.push(Arc::downgrade(&shot.key));
        Some(OcrJob {
            key: shot.key.clone(),
            root: view.profile_root.clone(),
            digest: shot.original_digest.clone(),
            pending: shot.pending_original.clone(),
            fallback: shot.thumbnail.clone(),
            prefer_zh: crate::ui_text::current_language() == DisplayLanguage::SimplifiedChinese,
            cancel: self.ocr_cancel.clone(),
        })
    }
    pub fn poll(&mut self) {
        self.poll_with(false);
    }
    fn poll_with(&mut self, draining: bool) {
        if self.job.is_some() && self.ready.load(Ordering::Acquire) {
            self.settle();
        }
        if self.job.is_some() {
            return;
        }
        let capture = self.view.borrow_mut().captures.pop_front();
        let sync = if capture.is_none() {
            self.view.borrow_mut().vector_syncs.pop_front()
        } else {
            None
        };
        if let Some(capture) = capture {
            self.start(Task::Capture(capture));
        } else if let Some(sync) = sync {
            self.start(Task::Vectors(sync));
        } else if let Some(batch) = {
            let view = self.view.borrow();
            view.previews.batch(&view.data)
        } {
            self.preview_failure = Some(batch.on_failure());
            self.start(Task::Previews(batch));
        } else if !self.failed && self.view.borrow().revision != self.saved {
            if let Some(store) = self.store.take() {
                let view = self.view.borrow();
                let data = view.data.clone();
                self.saving = view.revision;
                drop(view);
                self.start(Task::Save(store, data));
            }
        } else if !draining {
            if let Some(job) = self.next_ocr_job() {
                self.start(Task::IndexOcr(job));
            }
        }
    }
    pub fn shutdown(&mut self) {
        // History is a convenience cache and does not block workspace exit; cancel background OCR immediately while still draining captures, vector sidecars, and saves.
        self.ocr_cancel.store(true, Ordering::Release);
        loop {
            if self.job.is_some() {
                self.settle();
            }
            self.poll_with(true);
            if self.job.is_none() {
                break;
            }
        }
        self.ocr_cancel.store(false, Ordering::Release);
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_history_worker_tests.rs"]
mod tests;
