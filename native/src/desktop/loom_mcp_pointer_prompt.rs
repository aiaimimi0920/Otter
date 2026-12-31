//! Only the application pump resolves selections. Worker threads never own HWNDs.
use super::{
    document_window::DocumentWindow as Doc,
    loom_mcp_push_entry::Frozen,
    pin_egress_shortcuts as egress,
    pin_palette_source::{Evidence, Source},
    popup_frozen_worker::{Job, Slot},
    State,
};
use crate::{
    device_request_cancel::Cancel, loom_mcp_context_client::Target,
    loom_mcp_context_protocol::Push, ui_text::text as tr, workspace_id::UnitId,
};
use otter_core::mcp_context_policy::{clean_note, ContextLeaseTtl};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use windows::core::{Error, Result};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, PostMessageW, WM_NULL};
use zeroize::Zeroizing;

type Receipts = Vec<(String, [u32; 2])>;
type Delivery = std::result::Result<Receipts, PointerFailure>;
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum PointerFailure {
    LoomNotRunning,
    Unauthorized,
    PinNotReady,
    TransportFailed,
}
impl From<crate::loom_local_connection::Error> for PointerFailure {
    fn from(error: crate::loom_local_connection::Error) -> Self {
        use crate::{
            device_session_attempt::Error as Auth, device_session_client::Error as Client,
            loom_local_connection::Error::*,
        };
        match error {
            Discovery => Self::LoomNotRunning,
            DeviceDenied
            | AwaitingApproval
            | LanDisabled
            | LocalOnly
            | Session(Client::Protocol(
                Auth::PendingApproval | Auth::Credential | Auth::Expired | Auth::Http(401 | 403),
            )) => Self::Unauthorized,
            _ => Self::TransportFailed,
        }
    }
}
impl PointerFailure {
    fn key(self) -> &'static str {
        match self {
            Self::LoomNotRunning => "pointer-no-loom",
            Self::Unauthorized => "pointer-unauthorized",
            Self::PinNotReady => "pointer-not-ready",
            Self::TransportFailed => "pointer-transport",
        }
    }
}
type Authority = Option<(String, String)>;
fn authority(state: &State) -> Authority {
    let a = state.authorization.borrow();
    if a.connected {
        a.origin.clone().zip(a.loom_id.clone())
    } else {
        None
    }
}
struct Task {
    sequence: u32,
    stamps: Vec<(UnitId, Evidence, bool)>,
    authority: Authority,
    cancel: Arc<Cancel>,
    job: Job<Result<Delivery>>,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.cancel()
    }
}
#[derive(Default, Clone)]
pub(super) struct WorkerSlot {
    slot: Slot<Result<Delivery>>,
    pending: Rc<RefCell<Option<(u32, Evidence)>>>,
    active: Rc<RefCell<Option<Task>>>,
}
impl WorkerSlot {
    pub(super) fn bind_notify(&mut self, n: super::loom_execution_signal::Notify) {
        self.slot.bind_notify(n)
    }
    pub(super) fn reap(&self) {
        self.slot.reap()
    }
    pub(super) fn is_idle(&self) -> bool {
        self.slot.is_idle()
    }
    pub(super) fn deadline(&self) -> Option<std::time::Instant> {
        self.slot
            .deadline()
            .or_else(|| self.active.borrow().as_ref()?.job.deadline())
    }
    pub(super) fn cancel(&self) {
        self.pending.take();
        self.active.take();
    }
    #[cfg(test)]
    pub(super) fn retire_gated(
        &self,
        gate: std::sync::mpsc::Receiver<()>,
    ) -> Arc<std::sync::atomic::AtomicBool> {
        self.slot.retire_gated(Ok(Ok(vec![])), gate)
    }
    #[cfg(test)]
    pub(super) fn requested(&self) -> bool {
        self.pending.borrow().is_some()
    }
    pub(super) unsafe fn request(&self, hwnd: HWND, e: Evidence) -> Result<()> {
        if self.is_idle() && self.pending.borrow().is_none() {
            PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0))?;
            self.pending
                .replace(Some((GetClipboardSequenceNumber(), e)));
        }
        Ok(())
    }
}

#[path = "loom_mcp_pointer_format.rs"]
mod format;
use format::{anchors, prompt};
unsafe fn start(
    doc: &Doc,
    docs: &[Doc],
    selected: &[UnitId],
    sequence: u32,
    e: Evidence,
) -> Result<()> {
    let s = &doc.state;
    if !e.current(s) || !egress::eligible(s) {
        return Err(E_ABORT.into());
    }
    let pins = if (2..=16).contains(&selected.len()) && selected.contains(&s.unit_id) {
        selected
            .iter()
            .map(|id| {
                docs.iter().find(|d| {
                    d.is_alive()
                        && &d.state.unit_id == id
                        && !d.state.canvas.borrow().live_pin
                        && !d.state.is_art()
                        && !d.state.anim_active.get()
                })
            })
            .collect::<Option<Vec<_>>>()
    } else {
        None
    }
    .unwrap_or_else(|| vec![doc]);
    let mut stamps = Vec::new();
    let mut jobs = Vec::new();
    let initial = authority(s);
    for pin in &pins {
        let p = &pin.state;
        if !egress::eligible(p)
            || IsIconic(pin.window.0).as_bool()
            || !super::sensitive_review::output_ready(pin.window.0, p)
        {
            return Err(E_ABORT.into());
        }
        let (source, proof) = Source::capture_display(p).ok_or_else(|| Error::from(E_ABORT))?;
        stamps.push((p.unit_id.clone(), proof, p.force_redaction()));
        jobs.push((
            Zeroizing::new(anchors(p, source.bounds)),
            egress::shareable_ocr(p),
            source,
        ));
    }
    if !valid(docs, &stamps)
        || initial != authority(s)
        || sequence == 0
        || GetClipboardSequenceNumber() != sequence
    {
        return Err(E_ABORT.into());
    }
    let path = super::drag_input::profile().map_err(|_| Error::from(E_FAIL))?;
    let cancel = Arc::new(Cancel::new());
    let worker = cancel.clone();
    let remote = initial.clone();
    let job = s
        .loom_mcp_worker
        .slot
        .start_output("otter-pointer", move |stop| {
            let target = match Target::discover(
                &path,
                remote.as_ref().map(|(o, id)| (o.as_str(), id.as_str())),
                &worker,
            ) {
                Ok(target) => target,
                Err(error) => return Ok(Err(error.into())),
            };
            let mut receipts = Vec::new();
            for (note, ocr, source) in jobs {
                super::pin_palette_source::cancelled(stop)?;
                let Ok(f) = Frozen::capture(source, stop) else {
                    return Ok(Err(PointerFailure::PinNotReady));
                };
                let push = Push {
                    png: f.png,
                    digest: f.digest,
                    dimensions: f.dimensions,
                    lease: ContextLeaseTtl::Minutes15,
                    note,
                    ocr,
                };
                let handle = match target.send(&path, push, &worker) {
                    Ok(handle) => handle,
                    Err(error) => return Ok(Err(error.into())),
                };
                receipts.push((handle, f.dimensions));
            }
            Ok(Ok(receipts))
        })?;
    s.loom_mcp_worker.active.replace(Some(Task {
        sequence,
        stamps,
        authority: initial,
        cancel,
        job,
    }));
    Ok(())
}

unsafe fn valid(docs: &[Doc], stamps: &[(UnitId, Evidence, bool)]) -> bool {
    stamps.iter().all(|(id, e, private)| {
        docs.iter().any(|d| {
            &d.state.unit_id == id
                && d.is_alive()
                && !IsIconic(d.window.0).as_bool()
                && egress::eligible(&d.state)
                && d.state.force_redaction() == *private
                && e.current(&d.state)
        })
    })
}

/// Only the visual receipt changes. A guarded text copy is never an image-copy receipt.
pub(super) enum PointerNotice {
    Copied,
    NotCopied,
    Failed,
    Rejected(PointerFailure),
    NotSent,
}
impl PointerNotice {
    pub(super) unsafe fn show(self, hwnd: HWND, state: &State) -> Result<()> {
        use super::extension_notices::{self, Kind};
        let (key, kind) = match self {
            Self::Copied => ("pointer-copied", Kind::Success),
            Self::NotCopied => ("pointer-not-copied", Kind::Warning),
            Self::Failed => ("pointer-failure", Kind::Error),
            Self::NotSent => ("pointer-not-sent", Kind::Error),
            Self::Rejected(reason) => {
                use super::silent_capture_toast as toast;
                // Never replace a pending capture whose action still owns the staged image.
                if reason != PointerFailure::PinNotReady
                    && !toast::TOAST.with_borrow(|c| c.staged.is_some())
                    && toast::show(
                        hwnd,
                        Some(toast::cursor()),
                        toast::Tone::Warning,
                        tr("pin-mcp-menu"),
                        tr(reason.key()),
                        toast::Action::LoomSettings,
                        Some(5000),
                    )
                    .is_ok()
                {
                    return Ok(());
                }
                (reason.key(), Kind::Error)
            }
        };
        extension_notices::show_kind(hwnd, state, None, tr("pointer-title"), tr(key), kind)
    }
}

pub(super) unsafe fn pump(docs: &[Doc], selected: impl Fn() -> Vec<UnitId>) {
    for doc in docs {
        let s = &doc.state;
        let slot = &s.loom_mcp_worker;
        if !doc.is_alive() || s.session_end.paused() || s.exit_requested.get() {
            slot.cancel();
            continue;
        }
        let notice = |receipt: PointerNotice| {
            let _ = receipt.show(doc.window.0, s);
        };
        if let Some((seq, e)) = slot.pending.take() {
            if let Err(error) = start(doc, docs, &selected(), seq, e) {
                notice(if error.code() == E_ABORT {
                    PointerNotice::Rejected(PointerFailure::PinNotReady)
                } else {
                    PointerNotice::NotSent
                })
            }
        }
        let Some(mut task) = slot.active.take() else {
            continue;
        };
        let current = || valid(docs, &task.stamps) && task.authority == authority(s);
        if !current() {
            continue;
        }
        match task.job.poll() {
            None => {
                slot.active.replace(Some(task));
            }
            Some(Ok(Ok(Err(reason)))) => notice(PointerNotice::Rejected(reason)),
            Some(Ok(Ok(Ok(rows)))) if rows.len() == task.stamps.len() => {
                let copied = super::clipboard::copy_extension_text_guarded(
                    doc.window.0,
                    &prompt(&rows),
                    || GetClipboardSequenceNumber() == task.sequence && current(),
                    current,
                )
                .is_ok();
                notice(if copied {
                    PointerNotice::Copied
                } else {
                    PointerNotice::NotCopied
                });
            }
            _ => notice(PointerNotice::Failed),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointer_failures_distinguish_missing_loom_authorization_and_transport() {
        use crate::{
            device_session_attempt::Error as Auth, device_session_client::Error as Client,
            loom_local_connection::Error::*,
        };
        for (error, key) in [
            (Discovery, "pointer-no-loom"),
            (DeviceDenied, "pointer-unauthorized"),
            (
                Session(Client::Protocol(Auth::Http(403))),
                "pointer-unauthorized",
            ),
            (
                Session(Client::Protocol(Auth::Http(503))),
                "pointer-transport",
            ),
            (Session(Client::Deadline), "pointer-transport"),
            (Response, "pointer-transport"),
            (Stopped, "pointer-transport"),
        ] {
            assert_eq!(PointerFailure::from(error).key(), key);
        }
        assert_eq!(PointerFailure::PinNotReady.key(), "pointer-not-ready");
    }
    #[test]
    fn verified_prompt_preserves_order_json_and_blank_line() {
        let mut rows = vec![("@otter:ctx_abcdefghijkl".into(), [32, 48])];
        let p = prompt(&rows);
        assert!(
            p.contains("32×48")
                && p.contains(r#"{"handle": "@otter:ctx_abcdefghijkl"}"#)
                && p.ends_with("\n\n")
        );
        rows.push(("@otter:ctx_zyxwvutsrqpo".into(), [50, 60]));
        let p = prompt(&rows);
        assert!(
            p.contains("1. @otter:ctx_abcdefghijkl (32×48)\n2. @otter:ctx_zyxwvutsrqpo (50×60)")
        );
        assert!(p.contains("otter_get_visual_context"));
    }
}
