//! Only the explicit pin-menu selection starts this job. No inbound bridge or image clipboard formats.
use super::{display_snapshot, State};
use crate::ui_text::text;
use std::{
    fs::File,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::*, System::DataExchange::GetClipboardSequenceNumber, UI::WindowsAndMessaging::*,
    },
};

pub(super) const COMMAND: usize = 0x231e;
pub(super) const TIMER: usize = 0x4f9d;
// A delayed worker/UI wake must not publish on the strength of an old click.
// This deadline is for the pending offer, not retention of a delivered PNG.
const OFFER_TTL: Duration = Duration::from_secs(30);
type Prepared = (crate::clipboard_cache::Prepared, Vec<File>);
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
    sequence: u32,
    expires: Instant,
    worker: Option<JoinHandle<std::io::Result<Prepared>>>,
}
impl Job {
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
    let c = s.canvas.borrow();
    c.pinned
        && !c.live_pin
        && !s.is_art()
        // Extension overlays are not part of the editor compositor. Never
        // offer the underlying frame as if it were the visible pin.
        && c.extension_views.is_none()
        && c.minified.is_none()
        && c.image.is_some()
        && c.editor.draft().is_none()
        && !s.group_locked.get()
        && s.resolved_display.borrow().is_none()
        && !s.file_dialog.get()
        && !s.modals.blocked()
        && display_snapshot::ready(s)
}
pub(super) unsafe fn start(h: HWND, s: &State) -> Result<()> {
    start_at(
        h,
        s,
        super::drag_input::profile().map_err(|_| failure())?,
        GetClipboardSequenceNumber(),
    )
}
unsafe fn start_at(h: HWND, s: &State, root: PathBuf, sequence: u32) -> Result<()> {
    if !s.lifetime.owns(h) || !eligible(s) || s.ai_path.borrow().job.is_some() || sequence == 0 {
        return Err(failure());
    }
    super::extension_notices::clear_image_receipt(s);
    let expires = Instant::now() + OFFER_TTL;
    let c = s.canvas.borrow();
    let (image, editor) = display_snapshot::capture(&c, None).ok_or_else(failure)?;
    let style = super::export::style::Snapshot::capture(&c);
    let opacity = c.normal_opacity;
    let stamp = display_snapshot::Stamp::capture(&c, None);
    let policy = s.cache_policy.get();
    let permit = crate::edit_worker_budget::Permit::acquire_output().ok_or_else(failure)?;
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    if SetTimer(Some(h), TIMER, 50, None) == 0 {
        return Err(failure());
    }
    let work = std::thread::Builder::new()
        .name("otter-ai-path".into())
        .spawn(move || {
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
            let png = style
                .encoded_png(&image, &editor, opacity)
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
                || !eligible(s)
                || sequence() != job.sequence
                || !job.stamp.matches(&s.canvas.borrow(), None)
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
    let current = || {
        s.lifetime.owns(h)
            && eligible(s)
            && sequence() == job.sequence
            && job.stamp.matches(&s.canvas.borrow(), None)
            && now() < job.expires
            && !job.cancel.load(Ordering::Acquire)
    };
    if !current() {
        return Err(Error::new(E_ABORT, text("ai-path-failed")));
    }
    // Keep native stage diagnostics separate from the path-free user notice.
    let (cache, pins) = result.map_err(|e| Error::new(E_FAIL, format!("AI path staging: {e}")))?;
    let (path, file) = cache
        .commit_leased(&job.cancel)
        .map_err(|e| Error::new(E_FAIL, format!("AI path lease: {e}")))?;
    let path = path.to_str().ok_or_else(failure)?;
    if path.is_empty() || path.contains(['\r', '\n', '\0']) {
        return Err(failure());
    }
    super::clipboard::copy_extension_text_checked(h, path, current)?;
    s.ai_path.borrow_mut().lease = Some((file, pins));
    Ok(())
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "ai_clipboard_handoff_tests.rs"]
mod tests;
