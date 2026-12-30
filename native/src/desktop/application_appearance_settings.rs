//! Hand off explicit appearance changes to the existing profile publisher, including in a nested modal.
use super::{locale, Application};
use crate::{
    app_settings_document::{BeautifyPresets, BeautifySavedTemplate, Document},
    desktop::loom_execution_signal::{reap_deadline, Notify},
    settings_source::Source,
};
use otter_core::tool_style_presets::ToolStylePresets;
use otter_runtime::tool_profiles::SavedToolProfiles;
#[path = "appearance_tool_profiles.rs"]
mod tool_profiles;
use otter_core::unwind::JoinHandle;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

#[derive(Clone, Default)]
pub(in crate::desktop) struct Shared(Rc<RefCell<Owner>>);

#[derive(Default)]
struct Owner {
    theme: Option<neuro_mini_ui::theme::Preference>,
    context: Option<Context>,
    projected_document: Option<Arc<Document>>,
    saved: Option<(BeautifySavedTemplate, bool)>,
    beautify_presets: BeautifyPresets,
    beautify_presets_explicit: bool,
    presets: ToolStylePresets,
    last_tool_profiles: Option<SavedToolProfiles>,
    dirty_tool_profiles: Option<SavedToolProfiles>,
    tool_profile_revision: u64,
    job: Option<Save>,
    settled: Option<locale::SavedSettings>,
    preset_failed: bool,
}
impl Owner {
    fn project_document(&mut self, document: &Arc<Document>) {
        if self
            .projected_document
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, document))
        {
            return;
        }
        self.saved = document
            .export_beautify_memory()
            .expect("validated template");
        let persisted_presets = document
            .export_beautify_presets()
            .expect("validated beautify presets");
        self.beautify_presets_explicit = persisted_presets.is_some();
        self.beautify_presets = persisted_presets.unwrap_or_default();
        self.presets = document
            .tool_style_presets()
            .expect("validated style presets");
        self.project_tool_profiles(document);
        self.theme = Some(document.ui_theme().expect("validated theme"));
        self.projected_document = Some(document.clone());
    }

    #[inline(never)]
    fn reap_finished(&mut self) {
        let mut job = self.job.take().expect("finished appearance job");
        let result = job
            .worker
            .take()
            .expect("finished appearance worker")
            .join();
        let result = match result {
            Ok(Ok(saved)) => {
                self.project_document(saved.source.document());
                if let Some(context) = &mut self.context {
                    context.document = saved.source.document().clone();
                    context.source = Some(saved.source.clone());
                }
                self.settled = Some(saved);
                Ok(())
            }
            Ok(Err(locale::Outcome::Failed(error))) => {
                eprintln!("native-appearance-save: {error}");
                Err(error)
            }
            _ => Err("Settings transaction cancelled or incomplete".into()),
        };
        if let Some(completion) = &job.completion {
            if let Some(receipt) = completion.upgrade() {
                *receipt.borrow_mut() = Some(result);
            }
        } else if !job.silent {
            self.preset_failed |= result.is_err();
        }
    }
}
struct Context {
    source: Option<Arc<Source>>,
    path: PathBuf,
    document: Arc<Document>,
    notify: Notify,
}
struct Save {
    completion: Option<Weak<SaveResult>>,
    silent: bool,
    cancel: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<locale::SavedSettings, locale::Outcome>>>,
}

type SaveResult = RefCell<Option<Result<(), String>>>;

pub(in crate::desktop) struct Receipt(Rc<SaveResult>);

impl Receipt {
    pub(in crate::desktop) fn poll(&self, shared: &Shared) -> Option<Result<(), String>> {
        shared.reap();
        self.0.borrow_mut().take()
    }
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
    #[cfg(all(
        test,
        any(
            not(feature = "scoped-tests"),
            feature = "test-save",
            feature = "test-capture"
        )
    ))]
    pub(in crate::desktop) fn fixture(path: PathBuf) -> Self {
        let source = Source::new(path.clone(), std::fs::read(&path).unwrap()).unwrap();
        let document = source.document().clone();
        Self(Rc::new(RefCell::new(Owner {
            theme: Some(document.ui_theme().unwrap()),
            saved: document.export_beautify_memory().unwrap(),
            beautify_presets: document
                .export_beautify_presets()
                .unwrap()
                .unwrap_or_default(),
            beautify_presets_explicit: document.export_beautify_presets().unwrap().is_some(),
            presets: document.tool_style_presets().unwrap(),
            projected_document: Some(document.clone()),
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
    pub(in crate::desktop) fn ui_theme(&self) -> neuro_mini_ui::theme::Preference {
        self.0
            .borrow()
            .theme
            .unwrap_or(neuro_mini_ui::theme::Preference::Dark)
    }
    pub(in crate::desktop) fn saved_template(&self) -> Option<(BeautifySavedTemplate, bool)> {
        self.0.borrow().saved.clone()
    }
    pub(in crate::desktop) fn beautify_presets(&self) -> BeautifyPresets {
        self.0.borrow().beautify_presets.clone()
    }
    pub(in crate::desktop) fn active_beautify_settings(
        &self,
    ) -> crate::desktop::export::source_resolution::beautify::Settings {
        let owner = self.0.borrow();
        let slot = owner.beautify_presets.active_slot();
        let (template, balance) = owner
            .saved
            .as_ref()
            .filter(|_| !owner.beautify_presets_explicit)
            .map(|(t, balance)| (t, *balance))
            .unwrap_or((&slot.template, slot.auto_balance));
        crate::desktop::export::source_resolution::beautify::Settings::from_template(
            template, balance,
        )
    }
    pub(in crate::desktop) fn available(&self) -> bool {
        let owner = self.0.borrow();
        owner.context.is_some() && owner.job.is_none()
    }
    fn active(&self) -> bool {
        let owner = self.0.borrow();
        owner.job.is_some() || owner.settled.is_some()
    }
    pub(in crate::desktop) fn save_preset(
        &self,
        edit: impl FnOnce(&mut Document) -> Result<(), String>,
    ) -> Result<(), String> {
        self.start_with(None, false, edit)
    }
    pub(super) fn start_silent(
        &self,
        edit: impl FnOnce(&mut Document) -> Result<(), String>,
    ) -> Result<(), String> {
        self.start_with(None, true, edit)
    }
    pub(in crate::desktop) fn save_template(
        &self,
        edit: impl FnOnce(&mut Document) -> Result<(), String>,
    ) -> Result<Receipt, String> {
        let completion = Rc::new(RefCell::new(None));
        self.start_with(Some(Rc::downgrade(&completion)), false, edit)?;
        Ok(Receipt(completion))
    }
    fn start_with(
        &self,
        completion: Option<Weak<SaveResult>>,
        silent: bool,
        edit: impl FnOnce(&mut Document) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut owner = self.0.borrow_mut();
        let (disk, path, notify, mut document) = {
            let context = owner
                .context
                .as_ref()
                .filter(|_| owner.job.is_none())
                .ok_or("Settings profile is busy or read-only")?;
            (
                context.source.clone(),
                context.path.clone(),
                context.notify.clone(),
                (*context.document).clone(),
            )
        };
        edit(&mut document)?;
        if let Some(dirty) = owner.dirty_tool_profiles.take() {
            document.set_last_tool_profiles(&dirty)?;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (ready, worker) = locale::spawn_settings_save(
            "otter-appearance-save",
            disk,
            document,
            Some(path),
            &cancel,
            None,
            notify,
        )
        .map_err(|error| error.to_string())?;
        owner.job = Some(Save {
            completion,
            silent,
            cancel,
            ready,
            worker: Some(worker),
        });
        Ok(())
    }
    fn reap(&self) {
        let mut owner = self.0.borrow_mut();
        if owner
            .job
            .as_ref()
            .and_then(|j| j.worker.as_ref())
            .is_some_and(|w| w.is_finished())
        {
            owner.reap_finished();
        }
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

    pub(super) unsafe fn settle_appearance(&mut self, visible: bool) {
        self.appearance.reap();
        let result = self.appearance.0.borrow_mut().settled.take();
        if let Some(saved) = result {
            self.apply_settled_appearance(saved);
        }
        if !self.modals.blocked() {
            let failed = std::mem::take(&mut self.appearance.0.borrow_mut().preset_failed);
            if failed && visible && !self.exit_requested.get() {
                Self::show_preset_save_failed();
            }
        }
    }

    #[inline(never)]
    unsafe fn apply_settled_appearance(&mut self, saved: locale::SavedSettings) {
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

    #[inline(never)]
    unsafe fn show_preset_save_failed() {
        use windows::{
            core::{w, HSTRING},
            Win32::UI::WindowsAndMessaging::*,
        };
        crate::desktop::modal_message::show(
            None,
            &HSTRING::from(crate::ui_text::text("preset-slot-save-failed")),
            w!("Otter"),
            MB_OK | MB_ICONWARNING,
        );
    }

    pub(super) fn refresh_appearance_context(&self) {
        if self.appearance_busy() {
            return;
        }
        // The shared profile busy check also reads the appearance owner.
        let target = self.naming_profile_target.as_ref().filter(|target| {
            !self.locale_busy()
                && self.naming_save_job.is_none()
                && self.naming_import_job.is_none()
                && !self.exit_requested.get()
                && !self.session_end.paused()
                && self
                    .naming_source
                    .as_ref()
                    .is_none_or(|s| s.recovery_target().is_none() && s.path() == target.as_path())
        });
        let mut owner = self.appearance.0.borrow_mut();
        owner.project_document(&self.naming_document);
        let mut owner = {
            let mode = owner.theme.expect("projected theme");
            drop(owner);
            crate::desktop::strip_theme::publish(mode);
            self.appearance.0.borrow_mut()
        };
        // Writability can change without a new document. Recheck the gate,
        // but keep the prepared path and callback across ordinary messages.
        let Some(path) = target else {
            owner.context = None;
            return;
        };
        if owner.context.as_ref().is_some_and(|current| {
            current.path == *path
                && Arc::ptr_eq(&current.document, &self.naming_document)
                && match (&current.source, &self.naming_source) {
                    (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                    (None, None) => true,
                    _ => false,
                }
        }) {
            drop(owner);
            self.appearance.flush_dirty_tool_profiles();
            return;
        }
        owner.context = Some(Context {
            source: self.naming_source.clone(),
            path: path.clone(),
            document: self.naming_document.clone(),
            notify: self.execution_wake.callback(),
        });
        drop(owner);
        self.appearance.flush_dirty_tool_profiles();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use otter_core::tool_style_presets::{PresetFamily, StylePresetSlot};

    #[test]
    fn appearance_save_routes_failure_to_its_request_owner() {
        let shared = Shared::default();
        let receipt = Receipt(Rc::new(RefCell::new(None)));
        for completion in [Some(Rc::downgrade(&receipt.0)), None] {
            let worker = otter_core::unwind::spawn_typed_unnamed(|| {
                Err(locale::Outcome::Failed("fixture publish failure".into()))
            });
            let modal = completion.is_some();
            shared.0.borrow_mut().job = Some(Save {
                completion,
                silent: false,
                cancel: Arc::default(),
                ready: Arc::default(),
                worker: Some(worker),
            });
            let start = Instant::now();
            while shared.active() {
                shared.reap();
                assert!(start.elapsed() < std::time::Duration::from_secs(2));
                std::thread::yield_now();
            }
            assert_eq!(shared.0.borrow().preset_failed, !modal);
            assert_eq!(
                receipt.poll(&shared),
                modal.then(|| Err("fixture publish failure".into())),
            );
            assert!(receipt.poll(&shared).is_none());
        }
    }

    #[test]
    fn appearance_projection_replaces_values_only_for_a_new_settings_document() {
        let mut owner = Owner::default();
        let initial = Arc::new(Document::default());
        owner.project_document(&initial);
        owner.project_document(&initial);
        assert_eq!(Arc::strong_count(&initial), 2);

        let mut updated = (*initial).clone();
        let family = PresetFamily::StrokeAndShape;
        let StylePresetSlot::Geometry(mut style) = owner.presets.slot(family, 0) else {
            unreachable!()
        };
        style.width = 23.0;
        updated
            .write_style_preset(0, StylePresetSlot::Geometry(style))
            .unwrap();
        let updated = Arc::new(updated);
        owner.project_document(&updated);
        assert_eq!(Arc::strong_count(&initial), 1);
        assert_eq!(
            owner.presets.slot(family, 0),
            StylePresetSlot::Geometry(style)
        );
    }
}
