//! Hand off explicit appearance changes to the existing profile publisher, including in a nested modal.
use super::{locale, Application};
use crate::{
    app_settings_document::{BeautifySavedTemplate, Document},
    desktop::loom_execution_signal::{reap_deadline, CompletionSignal, Notify},
    settings_source::Source,
};
use otter_core::tool_style_presets::ToolStylePresets;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::Instant,
};

#[derive(Clone, Default)]
pub(in crate::desktop) struct Shared(Rc<RefCell<Owner>>);

#[derive(Default)]
struct Owner {
    context: Option<Context>,
    saved: Option<BeautifySavedTemplate>,
    presets: ToolStylePresets,
    job: Option<Save>,
    settled: Option<locale::SavedSettings>,
}
struct Context {
    source: Option<Arc<Source>>,
    path: PathBuf,
    document: Arc<Document>,
    notify: Notify,
}
struct Save {
    cancel: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<locale::SavedSettings, locale::Outcome>>>,
}
impl Drop for Save {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.cancel.store(true, Ordering::Release);
            let _ = worker.join();
        }
    }
}
impl Shared {
    #[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
    pub(in crate::desktop) fn fixture(path: PathBuf) -> Self {
        let source = Source::new(path.clone(), std::fs::read(&path).unwrap()).unwrap();
        let document = source.document().clone();
        Self(Rc::new(RefCell::new(Owner {
            saved: document.export_beautify_default().unwrap(),
            presets: document.tool_style_presets().unwrap(),
            context: Some(Context {
                source: Some(source),
                path,
                document,
                notify: Arc::new(|| {}),
            }),
            ..Owner::default()
        })))
    }

    pub(in crate::desktop) fn presets(&self) -> ToolStylePresets {
        self.0.borrow().presets
    }
    pub(in crate::desktop) fn saved_template(&self) -> Option<BeautifySavedTemplate> {
        self.0.borrow().saved.clone()
    }
    pub(in crate::desktop) fn available(&self) -> bool {
        let owner = self.0.borrow();
        owner.context.is_some() && owner.job.is_none()
    }
    fn active(&self) -> bool {
        let owner = self.0.borrow();
        owner.job.is_some() || owner.settled.is_some()
    }
    pub(in crate::desktop) fn start(
        &self,
        edit: impl FnOnce(&mut Document) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut owner = self.0.borrow_mut();
        let context = owner
            .context
            .as_ref()
            .filter(|_| owner.job.is_none())
            .ok_or("Settings profile is busy or read-only")?;
        let mut document = (*context.document).clone();
        edit(&mut document)?;
        let disk = context.source.clone();
        let path = context.path.clone();
        let notify = context.notify.clone();
        let ready = Arc::new(AtomicBool::new(false));
        let signal = ready.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let worker = std::thread::Builder::new()
            .name("otter-appearance-save".into())
            .spawn(move || {
                let _done = CompletionSignal::new(signal, notify);
                locale::publish_settings(disk, document, Some(path), &worker_cancel, None)
            })
            .map_err(|error| error.to_string())?;
        owner.job = Some(Save {
            cancel,
            ready,
            worker: Some(worker),
        });
        Ok(())
    }
    pub(in crate::desktop) fn poll(&self) -> Option<Result<(), String>> {
        let mut owner = self.0.borrow_mut();
        let job = owner.job.as_mut()?;
        if !job.worker.as_ref()?.is_finished() {
            return None;
        }
        let result = job.worker.take()?.join();
        owner.job = None;
        Some(match result {
            Ok(Ok(saved)) => {
                owner.saved = saved
                    .source
                    .document()
                    .export_beautify_default()
                    .expect("validated template");
                owner.presets = saved
                    .source
                    .document()
                    .tool_style_presets()
                    .expect("validated style presets");
                if let Some(context) = &mut owner.context {
                    context.document = saved.source.document().clone();
                    context.source = Some(saved.source.clone());
                }
                owner.settled = Some(saved);
                Ok(())
            }
            Ok(Err(locale::Outcome::Failed(error))) => {
                eprintln!("native-appearance-save: {error}");
                Err(error)
            }
            _ => Err("Settings transaction cancelled or incomplete".into()),
        })
    }
    pub(super) fn deadline(&self) -> Option<Instant> {
        let owner = self.0.borrow();
        if owner.settled.is_some() {
            return Some(Instant::now());
        }
        reap_deadline(&owner.job.as_ref()?.ready)
    }
}
impl Application {
    pub(super) fn appearance_busy(&self) -> bool {
        self.appearance.active()
    }

    pub(super) fn settle_appearance(&mut self) {
        self.appearance.poll();
        let result = self.appearance.0.borrow_mut().settled.take();
        if let Some(saved) = result {
            self.naming_document = saved.source.document().clone();
            self.naming_source = Some(saved.source);
            if let Some(warning) = saved.warning {
                eprintln!("native-appearance-published: {warning}");
            }
            for doc in &self.documents {
                unsafe {
                    super::super::edit_properties::refresh(&doc.state);
                }
            }
        }
    }

    pub(super) fn refresh_appearance_context(&self) {
        if self.appearance_busy() {
            return;
        }
        // The shared profile busy check also reads the appearance owner.
        let context = self
            .naming_profile_target
            .as_ref()
            .filter(|target| {
                !self.locale_busy()
                    && self.naming_save_job.is_none()
                    && self.naming_import_job.is_none()
                    && !self.exit_requested.get()
                    && !self.session_end.paused()
                    && self.naming_source.as_ref().is_none_or(|s| {
                        s.recovery_target().is_none() && s.path() == target.as_path()
                    })
            })
            .map(|path| Context {
                source: self.naming_source.clone(),
                path: path.clone(),
                document: self.naming_document.clone(),
                notify: self.execution_wake.callback(),
            });
        let mut owner = self.appearance.0.borrow_mut();
        owner.context = context;
        owner.saved = self
            .naming_document
            .export_beautify_default()
            .expect("validated template");
        owner.presets = self
            .naming_document
            .tool_style_presets()
            .expect("validated style presets");
    }
}
