//! One consent click binds the shown pixels, destination and options; failures never retry the POST.
use super::{
    clipboard,
    loom_mcp_push_entry::Frozen,
    loom_mcp_push_options as options, pin_egress_dialog as ui,
    pin_palette_source::Source,
    pin_print_preview_paint as paint,
    popup_frozen_worker::{Job, Slot},
};
use crate::{
    device_request_cancel::Cancel, loom_mcp_context_client::Target,
    loom_mcp_context_protocol::Push, ui_text::text as tr,
};
use std::{path::PathBuf, sync::Arc};
use windows::core::Result;
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EndDialog, GetDlgItem, IsWindow, PostMessageW,
    RegisterClassW, SetWindowLongPtrW, BS_PUSHBUTTON, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    ES_AUTOHSCROLL, HMENU, IDCANCEL, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WNDCLASSW,
    WS_CHILD, WS_POPUP,
};
use zeroize::Zeroizing;

struct Draft {
    frame: Frozen,
    targets: Vec<Arc<Target>>,
}
enum Work {
    Prepared(Draft),
    Posted(String),
}
#[derive(Clone, Default)]
pub(super) struct WorkerSlot(Slot<Result<Work>>);

impl WorkerSlot {
    pub(super) fn bind_notify(&mut self, notify: super::loom_execution_signal::Notify) {
        self.0.bind_notify(notify);
    }
    pub(super) fn reap(&self) {
        self.0.reap();
    }
    pub(super) fn is_idle(&self) -> bool {
        self.0.is_idle()
    }
    pub(super) fn deadline(&self) -> Option<std::time::Instant> {
        self.0.deadline()
    }
    #[cfg(test)]
    pub(super) fn retire_gated(
        &self,
        gate: std::sync::mpsc::Receiver<()>,
    ) -> Arc<std::sync::atomic::AtomicBool> {
        self.0.retire_gated(Ok(Work::Posted(String::new())), gate)
    }
}

struct Panel<'a> {
    owner: HWND,
    slot: Slot<Result<Work>>,
    current: &'a dyn Fn(Option<&Target>) -> bool,
    profile: PathBuf,
    draft: Option<Draft>,
    ocr: Option<Zeroizing<String>>,
    cancel: Arc<Cancel>,
    job: Option<Job<Result<Work>>>,
    attempted: bool,
    sequence: u32,
}

pub(super) unsafe fn open(
    hwnd: HWND,
    slot: &WorkerSlot,
    source: Source,
    ocr: Option<Zeroizing<String>>,
    profile: PathBuf,
    selected: Option<(String, String)>,
    current: &dyn Fn(Option<&Target>) -> bool,
) -> Result<()> {
    let cancel = Arc::new(Cancel::new());
    let worker = cancel.clone();
    let path = profile.clone();
    let job = slot
        .0
        .start_output("otter-mcp-visual-prepare", move |stop| {
            let frame = Frozen::capture(source, stop)?;
            super::pin_palette_source::cancelled(stop)?;
            let targets = Target::list(
                &path,
                selected.as_ref().map(|(o, id)| (o.as_str(), id.as_str())),
                &worker,
            )
            .into_iter()
            .map(Arc::new)
            .collect();
            Ok(Work::Prepared(Draft { frame, targets }))
        })?;
    ui::show(
        hwnd,
        Panel {
            owner: hwnd,
            slot: slot.0.clone(),
            current,
            profile,
            draft: None,
            ocr,
            cancel,
            job: Some(job),
            attempted: false,
            sequence: 0,
        },
        tr("pin-mcp-title"),
        tr("pin-mcp-confirm"),
        &options::layout(),
    )
}

impl Drop for Panel<'_> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Panel<'_> {
    unsafe fn target(&self, hwnd: HWND) -> Option<&Target> {
        self.draft
            .as_ref()?
            .targets
            .get(ui::index(hwnd, options::NODE)?)
            .map(Arc::as_ref)
    }
    unsafe fn selected(&self, hwnd: HWND) {
        let target = self.target(hwnd);
        options::detail(
            hwnd,
            target,
            target.is_some_and(|t| (self.current)(Some(t))),
        );
    }
    unsafe fn mark_stale(&mut self, hwnd: HWND) {
        self.cancel.cancel();
        self.job.take();
        options::disable(hwnd);
        ui::failure(hwnd, tr("pin-egress-stale"));
    }

    unsafe fn submit(&mut self, hwnd: HWND) -> Result<()> {
        self.submit_using(hwnd, |target, push, profile, cancel| {
            target
                .send(&profile, push, &cancel)
                .map_err(|_| E_FAIL.into())
        })
    }

    unsafe fn submit_using(
        &mut self,
        hwnd: HWND,
        send: impl FnOnce(Arc<Target>, Push, PathBuf, Arc<Cancel>) -> Result<String> + Send + 'static,
    ) -> Result<()> {
        if self.attempted {
            return Ok(());
        }
        let Some(index) = ui::index(hwnd, options::NODE) else {
            return Ok(());
        };
        let Some(target) = self.target(hwnd) else {
            return Ok(());
        };
        if !(self.current)(Some(target)) {
            self.mark_stale(hwnd);
            return Ok(());
        }
        let sequence = GetClipboardSequenceNumber();
        let (lease, note, include) = options::confirm(hwnd);
        let draft = self.draft.as_ref().expect("selected target");
        let target = draft.targets[index].clone();
        let push = Push {
            png: draft.frame.png.clone(),
            digest: draft.frame.digest.clone(),
            dimensions: draft.frame.dimensions,
            lease,
            note,
            // OCR is already bounded at capture. Keep its zeroized original
            // until the local worker is admitted, so a failed launch is retryable.
            ocr: include.then(|| self.ocr.clone()).flatten(),
        };
        let (profile, cancel) = (self.profile.clone(), self.cancel.clone());
        let job = self.slot.start_output("otter-mcp-visual-send", move |_| {
            send(target, push, profile, cancel).map(Work::Posted)
        })?;
        self.attempted = true;
        self.sequence = sequence;
        self.job = Some(job);
        self.ocr.take();
        options::disable(hwnd);
        ui::value(hwnd, ui::STATUS, tr("pin-mcp-sending"));
        Ok(())
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "loom_mcp_push_dialog_tests.rs"]
mod tests;

impl ui::Panel for Panel<'_> {
    unsafe fn init(&mut self, hwnd: HWND) {
        options::init(hwnd, self.ocr.is_some());
    }
    unsafe fn command(&mut self, hwnd: HWND, id: u16, code: u16) {
        if self.attempted {
            return;
        }
        if id == options::NODE && code == CBN_SELCHANGE as u16 {
            self.selected(hwnd);
        } else if id == ui::ACCEPT && code == 0 && self.submit(hwnd).is_err() {
            ui::failure(hwnd, tr("pin-mcp-failure"));
        }
    }
    unsafe fn tick(&mut self, hwnd: HWND) {
        self.slot.reap();
        if !(self.current)(None) {
            self.mark_stale(hwnd);
            return;
        }
        let Some(done) = self.job.as_mut().and_then(Job::poll) else {
            return;
        };
        self.job = None;
        match done {
            Ok(Ok(Work::Prepared(draft))) => {
                options::ready(hwnd, &draft.targets, &draft.frame.digest);
                self.draft = Some(draft);
                self.selected(hwnd);
                ui::redraw(hwnd);
            }
            Ok(Ok(Work::Posted(handle))) => {
                let copied = copy_handle(
                    self.owner,
                    &handle,
                    self.sequence,
                    || GetClipboardSequenceNumber(),
                    || !self.cancel.is_stopped() && (self.current)(None),
                )
                .is_ok();
                options::handle(hwnd, &handle, copied);
            }
            _ => ui::failure(hwnd, tr("pin-mcp-failure")),
        }
    }
    unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        paint::thumbnail(item, self.draft.as_ref().map(|d| &d.frame.preview));
    }
}

pub(super) unsafe fn copy_handle(
    owner: HWND,
    handle: &str,
    authorized_sequence: u32,
    sequence: impl FnOnce() -> u32,
    current: impl FnOnce() -> bool,
) -> Result<()> {
    clipboard::copy_extension_text_checked(owner, handle, || {
        authorized_sequence != 0 && sequence() == authorized_sequence && current()
    })
}
