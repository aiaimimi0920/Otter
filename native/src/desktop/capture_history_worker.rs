//! One application-history background slot; serialize loading/thumbnails/saving, keep no idle thread, and join all tasks on exit.
use crate::capture_history::{self as history, store::Store, Data};
use crate::desktop::capture_history_ui::{previews, Shared, View};
use std::{path::PathBuf, sync::Arc, thread::JoinHandle};
enum Output {
    Failed,
    Loaded(Result<(Store, Data), String>),
    Captured(Result<history::Screenshot, String>),
    Previews(previews::Decoded),
    Saved(Store, Result<Vec<Arc<()>>, String>),
}
pub(in crate::desktop::application) struct Owner {
    pub view: Shared,
    job: Option<JoinHandle<Output>>,
    store: Option<Store>,
    saved: u64,
    saving: u64,
    failed: bool,
    preview_failure: Option<previews::Decoded>,
    ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    notify: std::sync::Arc<dyn Fn() + Send + Sync>,
}
impl Owner {
    pub fn new(view: Shared, notify: std::sync::Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            view,
            job: None,
            store: None,
            saved: 0,
            saving: 0,
            failed: false,
            preview_failure: None,
            ready: Default::default(),
            notify,
        }
    }
    pub fn install(&mut self, root: Option<PathBuf>) {
        if let Some(root) = root {
            self.start(move || {
                let result = crate::desktop::Apartment::new()
                    .map_err(|e| e.to_string())
                    .and_then(|_com| Store::open(&root));
                Output::Loaded(result)
            });
        }
    }
    fn start(&mut self, run: impl FnOnce() -> Output + Send + 'static) {
        debug_assert!(self.job.is_none());
        let notify = self.notify.clone();
        self.ready
            .store(false, std::sync::atomic::Ordering::Release);
        let ready = self.ready.clone();
        match std::thread::Builder::new()
            .name("otter-history".into())
            .spawn(move || {
                let output = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                    .unwrap_or(Output::Failed);
                ready.store(true, std::sync::atomic::Ordering::Release);
                notify();
                output
            }) {
            Ok(job) => self.job = Some(job),
            Err(error) => self.job_failed(error.to_string()),
        }
    }
    fn job_failed(&mut self, error: String) {
        // A codec worker that cannot start/finish must not disable saves or retry every tick.
        if let Some(decoded) = self.preview_failure.take() {
            self.publish_previews(decoded);
        } else {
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
        self.view.borrow_mut().status = Some(crate::ui_text::format(
            "capture-history-save-failed",
            &[("error", error.to_string().into())],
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
            Output::Captured(result) => match result {
                Ok(entry) => self.view.borrow_mut().screenshot(entry),
                Err(error) => {
                    self.view.borrow_mut().status = Some(crate::ui_text::format(
                        "capture-history-add-failed",
                        &[("error", error.to_string().into())],
                    ));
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
                        self.view.borrow_mut().clear_flushed_originals(&flushed);
                    }
                    Err(error) => self.error(error),
                }
            }
        }
    }
    pub fn poll(&mut self) {
        if self.job.is_some() && self.ready.load(std::sync::atomic::Ordering::Acquire) {
            self.settle();
        }
        if self.job.is_some() {
            return;
        }
        let capture = self.view.borrow_mut().captures.pop_front();
        if let Some(capture) = capture {
            self.start(move || {
                Output::Captured(history::image::capture_entry(
                    capture.id,
                    &capture.image,
                    capture.at,
                    capture.origin,
                    capture.region,
                    capture.monitors,
                ))
            });
        } else if let Some(batch) = {
            let view = self.view.borrow();
            view.previews.batch(&view.data)
        } {
            self.preview_failure = Some(batch.on_failure());
            self.start(move || Output::Previews(batch.decode()));
        } else if !self.failed && self.view.borrow().revision != self.saved {
            if let Some(mut store) = self.store.take() {
                let view = self.view.borrow();
                let data = view.data.clone();
                self.saving = view.revision;
                drop(view);
                self.start(move || {
                    let result = store.save(&data);
                    Output::Saved(store, result)
                });
            }
        }
    }
    pub fn shutdown(&mut self) {
        // History is a convenience cache and does not block workspace exit; every worker in this batch still always has a join owner.
        loop {
            if self.job.is_some() {
                self.settle();
            }
            self.poll();
            if self.job.is_none() {
                break;
            }
        }
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
#[path = "capture_history_worker_tests.rs"]
mod tests;
