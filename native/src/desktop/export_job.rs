//! Allow one export task at a time; share pixels through Arc and enable completion checks only while tasks exist.
use super::{export, State};
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindow, KillTimer, SetTimer, MB_ICONERROR, MB_ICONWARNING, MB_OK, MESSAGEBOX_STYLE,
};

pub(super) const EXPORT_TIMER: usize = 0x4F54;
#[path = "export_default.rs"]
mod default_save;
#[path = "export_save_dialog.rs"]
mod options_panel;
pub(super) use options_panel::preference::Preference as ExportPreference;
pub(super) use options_panel::watermark::{WatermarkContext, WatermarkKeys};
#[path = "export_art_file.rs"]
pub(super) mod art_file;
#[path = "export_original.rs"]
pub(super) mod original;
pub(super) use default_save::start as start_default;

pub(super) struct ExportPanel {
    window: options_panel::window::Window<'static>,
    // A direct region export owns independent pixels, not the initiating pin.
    stamp: Option<super::display_snapshot::Stamp>,
}

use super::file_dialog::Guard as Dialog;

fn snapshot_if_current(
    canvas: &super::canvas::Canvas,
    frame: Option<&super::display_frame::Frame>,
    stamp: &super::display_snapshot::Stamp,
) -> Option<(super::image::Image, crate::editor::Editor)> {
    if !stamp.matches(canvas, frame) {
        return None;
    }
    super::display_snapshot::output(canvas, frame)
}

#[derive(Debug)]
enum Outcome {
    Saved,
    // Actual published file, composite extent, and whether this is a page set.
    Published(PathBuf, (u32, u32), bool),
    // Publication succeeded, but the previous file is still recoverable.
    Warning(String),
}

pub(super) struct ExportJob {
    worker: Option<JoinHandle<Result<Outcome, String>>>,
    _permit: crate::edit_worker_budget::Permit<'static>,
}
impl ExportJob {
    pub(super) fn start(
        operation: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        Self::start_with_outcome(move || operation().map(|()| Outcome::Saved))
    }

    fn start_with_outcome(
        operation: impl FnOnce() -> Result<Outcome, String> + Send + 'static,
    ) -> Result<Self, String> {
        let permit = crate::edit_worker_budget::Permit::acquire_output()
            .ok_or("Native output worker limit reached")?;
        let worker = spawn_typed("otter-export", operation).map_err(|error| error.to_string())?;
        Ok(Self {
            worker: Some(worker),
            _permit: permit,
        })
    }

    pub(super) fn is_finished(&self) -> bool {
        self.worker.as_ref().is_some_and(JoinHandle::is_finished)
    }

    pub(super) fn complete(self) -> Result<(), String> {
        // A retired pin no longer owns an HWND for a warning.
        self.complete_with(|_| eprintln!("native-export: original retained after overwrite"))
            .map(|_| ())
    }

    fn complete_with(mut self, warn: impl FnOnce(&str)) -> Result<Outcome, String> {
        let outcome = self
            .worker
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("Export worker failed".into()))?;
        if let Outcome::Warning(message) = &outcome {
            warn(message);
        }
        Ok(outcome)
    }
}
impl Drop for ExportJob {
    fn drop(&mut self) {
        // Do not leak unfinished writes into unowned background tasks; wait for this export on exit.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn source_app(state: &State) -> Option<String> {
    match state.resolved_display.borrow().as_ref() {
        Some(frame) => frame.naming.as_ref().map(|n| n.app.clone()),
        None => state.canvas.borrow().source_naming().map(|n| n.app.clone()),
    }
}

pub(super) unsafe fn start(hwnd: HWND, state: &State) {
    #[cfg(test)]
    let started = std::time::Instant::now();

    if state.export.borrow().is_some()
        || state.export_panel.borrow().is_some()
        || (state.resolved_display.borrow().is_none() && state.canvas.borrow().image.is_none())
    {
        return;
    }
    let Some(_dialog) = Dialog::begin(&state.file_dialog) else {
        return;
    };
    if !super::display_snapshot::ready(state) {
        report(hwnd, crate::ui_text::text("display-output-edit-pending"));
        return;
    }
    let stamp = super::display_snapshot::Stamp::capture(
        &state.canvas.borrow(),
        state.resolved_display.borrow().as_ref(),
    );
    let Some((image, editor)) = snapshot_if_current(
        &state.canvas.borrow(),
        state.resolved_display.borrow().as_ref(),
        &stamp,
    ) else {
        return;
    };
    let source = export::codec::Source {
        image,
        editor,
        opacity: state.canvas.borrow().normal_opacity,
        style: export::style::Snapshot::capture_output(
            &state.canvas.borrow(),
            state.resolved_display.borrow().as_ref(),
        ),
    };
    let stem = super::export_naming::suggested(state)
        .and_then(|s| s.strip_suffix(".png").map(str::to_owned))
        .unwrap_or_else(|| "Otter_export".to_owned());
    let preference = match options_panel::preference::Preference::current() {
        Ok(value) => value,
        Err(error) => {
            report(hwnd, &error);
            return;
        }
    };
    let app = source_app(state);
    let zoom = super::pin_export_zoom::snapshot(state);
    match options_panel::window::open(hwnd, state, source, stem, &preference, app, zoom) {
        Ok(window) => {
            #[cfg(test)]
            if std::env::var_os("OTTER_NATIVE_SMOKE_TIMING").is_some() {
                eprintln!("export opened {:?}", started.elapsed());
            }

            state.export_panel.replace(Some(ExportPanel {
                window,
                stamp: Some(stamp),
            }));
        }
        Err(error) => {
            if IsWindow(Some(hwnd)).as_bool() {
                report(hwnd, &error.to_string());
            }
        }
    }
}

pub(super) unsafe fn settle_panel(hwnd: HWND, state: &State) {
    // A quick save may still own the worker. Its completion timer will wake the
    // outer pump again; never replace the job or join it on the UI thread.
    if state.export.borrow().is_some()
        || !state
            .export_panel
            .borrow()
            .as_ref()
            .is_some_and(|p| !p.window.bound())
    {
        return;
    }
    let Some(ExportPanel { window, stamp }) = state.export_panel.take() else {
        return;
    };
    if !state.lifetime.owns(hwnd) || state.session_end.paused() {
        return;
    }
    let choice = match window.finish() {
        Ok(Some(choice)) => choice,
        Ok(None) => return,
        Err(e) => {
            report(hwnd, &e.to_string());
            return;
        }
    };
    if !choice.format.accepts(&choice.path) {
        report(hwnd, crate::ui_text::text("export-extension-mismatch"));
        return;
    }
    if stamp.is_some_and(|stamp| {
        state.inline_text.borrow().is_some()
            || !stamp.matches(
                &state.canvas.borrow(),
                state.resolved_display.borrow().as_ref(),
            )
    }) {
        report(hwnd, crate::ui_text::text("export-document-changed"));
        return;
    };
    schedule(hwnd, state, || {
        ExportJob::start_with_outcome(move || choice.commit())
    });
}

fn default_export_directory() -> PathBuf {
    if let Some(pictures) = std::env::var_os("USERPROFILE")
        .map(|home| PathBuf::from(home).join("Pictures"))
        .filter(|dir| dir.is_dir())
    {
        return pictures;
    }
    let override_root = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
    let local = std::env::var_os("LOCALAPPDATA");
    if let Ok(Some(selection)) =
        crate::settings_profile::select(None, override_root.as_deref(), local.as_deref(), false)
    {
        if let Some(root) = selection.path.parent().map(Path::to_path_buf) {
            return root.join("saved");
        }
    }
    std::env::temp_dir()
}

/// The region owner already holds its modal guard. Never install a temporary pin
/// or borrow the host's editable document to export an independent capture.
pub(super) unsafe fn capture_dialog(
    hwnd: HWND,
    state: &State,
    image: super::image::Image,
) -> windows::core::Result<()> {
    use windows::{core::Error, Win32::Foundation::E_FAIL};
    if state.export.borrow().is_some() || state.export_panel.borrow().is_some() {
        return Err(Error::new(
            E_FAIL,
            crate::ui_text::text("export-start-busy"),
        ));
    }
    let preference =
        options_panel::preference::Preference::current().map_err(|e| Error::new(E_FAIL, e))?;
    let source = export::codec::Source {
        image,
        editor: Default::default(),
        opacity: 1.0,
        style: Default::default(),
    };
    let window = options_panel::window::open(
        hwnd,
        state,
        source,
        "Otter_capture".into(),
        &preference,
        None,
        None,
    )?;
    state.export_panel.replace(Some(ExportPanel {
        window,
        stamp: None,
    }));
    Ok(())
}

pub(super) unsafe fn spawn(
    hwnd: HWND,
    state: &State,
    operation: impl FnOnce() -> Result<(), String> + Send + 'static,
) {
    schedule(hwnd, state, || ExportJob::start(operation));
}

unsafe fn schedule(hwnd: HWND, state: &State, start: impl FnOnce() -> Result<ExportJob, String>) {
    if SetTimer(Some(hwnd), EXPORT_TIMER, 100, None) == 0 {
        report(hwnd, crate::ui_text::text("export-schedule-failed"));
        return;
    }
    match start() {
        Ok(job) => *state.export.borrow_mut() = Some(job),
        Err(error) => {
            let _ = KillTimer(Some(hwnd), EXPORT_TIMER);
            report(
                hwnd,
                &crate::ui_text::format1("export-start-failed", "error", error.to_string()),
            );
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "export_job_tests.rs"]
mod tests;

pub(super) unsafe fn finish(hwnd: HWND, state: &State) {
    let ready = state
        .export
        .borrow()
        .as_ref()
        .is_some_and(ExportJob::is_finished);
    if !ready {
        return;
    }
    let job = state.export.borrow_mut().take().unwrap();
    let _ = KillTimer(Some(hwnd), EXPORT_TIMER);
    match job.complete_with(|message| notice(hwnd, message, MB_ICONWARNING)) {
        Ok(Outcome::Published(path, (w, h), split)) => {
            let key = if split {
                "pin-export-pages"
            } else {
                "pin-export-done"
            };
            let title = crate::ui_text::format1(key, "size", format!("{w} × {h} px"));
            use super::silent_capture_toast::{self as toast, Action, Tone};
            let message = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            state.last_export.replace(Some(path.clone()));
            // An unrelated export must not consume the pending OCR/capture image.
            if toast::TOAST.with_borrow(|c| c.staged.is_some())
                || toast::show(
                    hwnd,
                    Some(toast::cursor()),
                    Tone::Success,
                    &title,
                    &message,
                    Action::LocateExport(path),
                    Some(3500),
                )
                .is_err()
            {
                if let Err(error) =
                    super::extension_notices::show(hwnd, state, None, &title, &message)
                {
                    eprintln!("native-export: receipt unavailable: {error}");
                }
            }
        }
        Ok(_) => (),
        Err(error) => report(hwnd, &error),
    }
}

unsafe fn report(hwnd: HWND, message: &str) {
    notice(hwnd, message, MB_ICONERROR);
}

unsafe fn notice(hwnd: HWND, message: &str, icon: MESSAGEBOX_STYLE) {
    let message = HSTRING::from(message);
    crate::desktop::modal_message::show(
        Some(hwnd),
        PCWSTR(message.as_ptr()),
        &HSTRING::from(crate::ui_text::text("export-title")),
        MB_OK | icon,
    );
}
