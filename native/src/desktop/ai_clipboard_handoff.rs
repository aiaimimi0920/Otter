//! Only the explicit pin-menu selection starts this job. No inbound bridge or image clipboard formats.
use super::{display_snapshot, State};
use crate::ui_text::text;
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    fs::File,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::*, System::DataExchange::GetClipboardSequenceNumber, UI::WindowsAndMessaging::*,
    },
};
#[path = "ai_context_bundle.rs"]
mod bundle;

pub(super) const COMMAND: usize = 0x231e;
pub(super) const BUNDLE: usize = 0x2362;
pub(super) fn handles(id: usize) -> bool {
    matches!(id, COMMAND | BUNDLE)
}
pub(super) const TIMER: usize = 0x4f9d;
// A delayed worker/UI wake must not publish on the strength of an old click.
// This deadline is for the pending offer, not retention of a delivered PNG.
const OFFER_TTL: Duration = Duration::from_secs(30);
type Prepared = (
    crate::clipboard_cache::Prepared,
    Vec<File>,
    otter_core::ai_vision_optimize::Transform,
);
#[derive(Default)]
pub(super) struct Owner {
    pub job: Option<Job>,
    // One current path per pin. The file and its directory chain cannot be replaced
    // while offered; after release, ordinary receipt-based cache retention applies.
    lease: Option<(File, Vec<File>)>,
}
pub(super) struct Job {
    cancel: Arc<AtomicBool>,
    stamp: display_snapshot::Stamp,
    base: std::sync::Weak<crate::pixels::Storage>,
    private: bool,
    bundle: Option<bundle::Context>,
    sequence: u32,
    expires: Instant,
    worker: Option<JoinHandle<std::io::Result<Prepared>>>,
}
impl Job {
    fn current(&self, s: &State) -> bool {
        if self.private != s.force_redaction() || !available(s, self.bundle.is_some()) {
            return false;
        }
        let c = s.canvas.borrow();
        self.stamp.matches(&c, None)
            && c.image
                .as_ref()
                .is_some_and(|im| self.base.ptr_eq(&im.pixels.downgrade()))
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release)
    }
    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
fn failure() -> Error {
    Error::new(E_FAIL, text("ai-path-failed"))
}
pub(super) fn eligible(s: &State) -> bool {
    // The extension pump also binds empty view sets on ordinary static pins.
    display_snapshot::static_pin_ready(s)
        && s.canvas
            .borrow()
            .extension_views
            .as_ref()
            .is_none_or(|views| views.is_empty())
}
pub(super) fn bundle_eligible(s: &State) -> bool {
    super::pin_egress_shortcuts::eligible(s)
}
fn available(s: &State, bundle: bool) -> bool {
    if bundle {
        bundle_eligible(s)
    } else {
        eligible(s)
    }
}
pub(super) unsafe fn start(h: HWND, s: &State, id: usize) -> Result<()> {
    let bundle = id == BUNDLE;
    if !s.lifetime.owns(h) || !available(s, bundle) || s.ai_path.borrow().job.is_some() {
        return Err(failure());
    }
    // Both dialogs pump messages. Bind the click to the same committed image,
    // policy and clipboard, not whatever happens to be current after consent.
    let sequence = GetClipboardSequenceNumber();
    let private = s.force_redaction();
    let stamp = display_snapshot::Stamp::capture(&s.canvas.borrow(), None);
    let base = s
        .canvas
        .borrow()
        .image
        .as_ref()
        .ok_or_else(failure)?
        .pixels
        .downgrade();
    if private && !super::sensitive_review::confirm(h, s)? {
        return Ok(());
    }
    let mut vision = s.ai_vision_prefs.get();
    if bundle {
        if !s.lifetime.owns(h) || private != s.force_redaction() {
            return Err(failure());
        }
        let _modal = super::file_dialog::Guard::begin(&s.file_dialog).ok_or_else(failure)?;
        let Some(choice) = super::modal_message::confirm_ai_bundle(h, vision, private) else {
            return Ok(());
        };
        vision = choice;
    }
    if !s.lifetime.owns(h)
        || private != s.force_redaction()
        || sequence != GetClipboardSequenceNumber()
        || !stamp.matches(&s.canvas.borrow(), None)
        || !s
            .canvas
            .borrow()
            .image
            .as_ref()
            .is_some_and(|im| base.ptr_eq(&im.pixels.downgrade()))
    {
        return Err(failure());
    }
    launch_with_vision(
        h,
        s,
        super::drag_input::profile().map_err(|_| failure())?,
        sequence,
        bundle,
        vision,
    )
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
unsafe fn start_at(h: HWND, s: &State, root: PathBuf, sequence: u32) -> Result<()> {
    launch(h, s, root, sequence, false)
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
unsafe fn launch(h: HWND, s: &State, root: PathBuf, sequence: u32, bundle: bool) -> Result<()> {
    launch_with_vision(h, s, root, sequence, bundle, s.ai_vision_prefs.get())
}
unsafe fn launch_with_vision(
    h: HWND,
    s: &State,
    root: PathBuf,
    sequence: u32,
    bundle: bool,
    vision: otter_core::wave3_prefs::AiVisionPrefs,
) -> Result<()> {
    if !s.lifetime.owns(h)
        || !available(s, bundle)
        || s.ai_path.borrow().job.is_some()
        || sequence == 0
    {
        return Err(failure());
    }
    super::extension_notices::clear_image_receipt(s);
    let expires = Instant::now() + OFFER_TTL;
    let c = s.canvas.borrow();
    let (image, editor) = display_snapshot::capture(&c, None).ok_or_else(failure)?;
    let private = s.force_redaction();
    let base = image.pixels.downgrade();
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(h).clamp(96, 768);
    let bundle = bundle
        .then(|| bundle::Context::capture(s, &image, &editor, private, dpi))
        .transpose()?;
    let style = super::export::style::Snapshot::capture_output(&c, None);
    let opacity = c.normal_opacity;
    let stamp = display_snapshot::Stamp::capture(&c, None);
    let policy = s.cache_policy.get();
    let permit = crate::edit_worker_budget::Permit::acquire_output().ok_or_else(failure)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    if SetTimer(Some(h), TIMER, 50, None) == 0 {
        return Err(failure());
    }
    let work = spawn_typed("otter-ai-path", move || {
        let _permit = permit;
        if signal.load(Ordering::Acquire) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        // Reject UNC, device namespaces and reparse points before creating or staging anything.
        let _root = crate::install_file_leases::shared_directories(&root)?;
        let directory = root.join("clipboard_cache");
        match std::fs::create_dir(&directory) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        // Cache publication renames a child in this directory. Pin against
        // rename/delete, but allow child writes; the PNG has its own read-only lease.
        let pins = crate::install_file_leases::shared_directories(&directory)?;
        if signal.load(Ordering::Acquire) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
        let (png, transform) = style
            .encoded_optimized_png(&image, &editor, opacity, vision, &signal)
            .map_err(std::io::Error::other)?;
        // A fixed stem avoids exposing document titles or naming-template metadata.
        Ok((
            crate::clipboard_cache::stage_with_policy(
                &root,
                "otter-context",
                png,
                &signal,
                policy,
            )?,
            pins,
            transform,
        ))
    });
    let worker = work.map_err(|_| {
        let _ = KillTimer(Some(h), TIMER);
        failure()
    })?;
    s.copy_authority
        .replace(cancel.clone())
        .store(true, Ordering::Release);
    s.ai_path.borrow_mut().job = Some(Job {
        worker: Some(worker),
        cancel,
        stamp,
        base,
        private,
        bundle,
        sequence,
        expires,
    });
    Ok(())
}
pub(super) unsafe fn poll(h: HWND, s: &State) {
    if finish(h, s, || GetClipboardSequenceNumber()).is_err() {
        let _ = super::extension_notices::show(
            h,
            s,
            None,
            text("ai-path-copy"),
            text("ai-path-failed"),
        );
    }
}
unsafe fn finish(h: HWND, s: &State, sequence: impl Fn() -> u32) -> Result<()> {
    finish_with_clock(h, s, sequence, Instant::now)
}
unsafe fn finish_with_clock(
    h: HWND,
    s: &State,
    sequence: impl Fn() -> u32,
    now: impl Fn() -> Instant,
) -> Result<()> {
    {
        let owner = s.ai_path.borrow();
        let Some(job) = owner.job.as_ref() else {
            return Ok(());
        };
        if !job.is_finished() {
            if !s.lifetime.owns(h)
                || !job.current(s)
                || sequence() != job.sequence
                || now() >= job.expires
            {
                job.cancel();
            }
            return Ok(());
        }
    }
    let mut job = s.ai_path.borrow_mut().job.take().unwrap();
    let _ = KillTimer(Some(h), TIMER);
    let result = job.worker.take().unwrap().join().map_err(|_| failure())?;
    let authorized = || {
        s.lifetime.owns(h)
            && job.current(s)
            && job.bundle.as_ref().is_none_or(|b| b.ocr_current(s))
            && now() < job.expires
            && !job.cancel.load(Ordering::Acquire)
    };
    let current = || sequence() == job.sequence && authorized();
    if !current() {
        return Err(Error::new(E_ABORT, text("ai-path-failed")));
    }
    // Keep native stage diagnostics separate from the path-free user notice.
    let (cache, pins, transform) =
        result.map_err(|e| Error::new(E_FAIL, format!("AI path staging: {e}")))?;
    let (path, file) = cache
        .commit_leased(&job.cancel)
        .map_err(|e| Error::new(E_FAIL, format!("AI path lease: {e}")))?;
    let path = path.to_str().ok_or_else(failure)?;
    if path.is_empty() || path.contains(['\r', '\n', '\0']) {
        return Err(failure());
    }
    let json = job
        .bundle
        .as_ref()
        .map(|b| b.publish(path, &transform))
        .transpose()?;
    // EmptyClipboard changes the sequence itself. Recheck the policy, pixels
    // and OCR a final time after any previous owner's reentrant notifications.
    super::clipboard::copy_extension_text_guarded(
        h,
        json.as_ref().map_or(path, |j| j.as_str()),
        current,
        authorized,
    )?;
    s.ai_path.borrow_mut().lease = Some((file, pins));
    Ok(())
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "ai_clipboard_handoff_tests.rs"]
mod tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "ai_vision_handoff_tests.rs"]
mod vision_tests;
