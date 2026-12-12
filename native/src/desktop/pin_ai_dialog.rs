//! One modal session binds the selected window instances and exact display
//! versions. Workers never borrow a window, an editor, or the workspace.
use super::Application;
use crate::{
    desktop::{
        display_snapshot, file_dialog, modal_message, pin_egress_dialog as ui,
        pin_egress_shortcuts as egress,
        pin_palette_source::{Evidence, Source},
        pin_print_preview_paint as paint,
        popup_frozen_worker::{Job, Slot},
        sensitive_review, State,
    },
    device_request_cancel::Cancel,
    image_decode::Image,
    loom_image_task::{Candidate, Fault, Input, Kind, Target, MAX_SIDE},
    pixels::Pixels,
    ui_text::{format as message, text as tr},
};
use std::{
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::*,
        UI::{Controls::DRAWITEMSTRUCT, WindowsAndMessaging::*},
    },
};
use zeroize::Zeroizing;

#[path = "pin_ai_form.rs"]
mod form;
#[path = "pin_ai_overlay.rs"]
mod overlay;
#[path = "pin_ai_pick.rs"]
mod pick;
#[path = "pin_ai_preview.rs"]
mod preview;
#[path = "pin_ai_review.rs"]
mod review;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_ai_window_tests.rs"]
mod tests;
use preview::Picture;

type Task<T> = std::result::Result<T, Fault>;
pub(in crate::desktop) type WorkerSlot = Slot<Result<Delivery>>;
pub(in crate::desktop) struct Delivery(Task<Change>);
enum Change {
    Opened(Arc<Target>, Picture),
    Reference(Picture),
    Preview(Candidate, preview::Results),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Draft,
    Review(usize),
    Running,
    Preview,
    Failed,
}
struct Pin<'a> {
    app: &'a Application,
    hwnd: HWND,
    state: &'a State,
    label: String,
}
impl Pin<'_> {
    fn available(&self, private: bool) -> bool {
        let s = self.state;
        s.lifetime.owns(self.hwnd)
            && self.app.workspace.contains(&s.unit_id)
            // A modal session owns the main pin's file-dialog guard. Recheck
            // the actual workspace policy, not the general modal start gate.
            && !self.app.workspace.group_of(&s.unit_id).is_some_and(|g| g.hidden || g.locked)
            && unsafe { IsWindowVisible(self.hwnd) }.as_bool()
            && !unsafe { IsIconic(self.hwnd) }.as_bool()
            && !crate::desktop::tray::is_hidden(s)
            && !s.session_end.paused()
            && !s.pin_locked.get()
            && !s.group_locked.get()
            && !s.is_art()
            && s.force_redaction() == private
            && Source::display_available(s)
            && s.canvas.try_borrow().is_ok_and(|c| c.editor.draft().is_none())
            && display_snapshot::ready(s)
            && egress::overlays_composited(s)
    }
    fn current(&self, evidence: &Evidence, private: bool) -> bool {
        self.available(private) && evidence.current(self.state)
    }
}

struct Dialog<'a> {
    pins: Vec<Pin<'a>>,
    available: Vec<usize>,
    picker: pick::Picker,
    selected: Vec<(usize, Evidence)>,
    workspace: &'a dyn Fn() -> bool,
    private: bool,
    mask: Option<Pixels>,
    job: Option<Job<Result<Delivery>>>,
    recheck: Option<mpsc::Receiver<mpsc::SyncSender<()>>>,
    cancel: Arc<Cancel>,
    target: Option<Arc<Target>>,
    pictures: Vec<Picture>,
    modes: Vec<Kind>,
    mode: Option<Kind>,
    prompt: Zeroizing<String>,
    phase: Phase,
    reviewed: review::Consent,
    view: usize,
    previews: Vec<Image>,
    overlay: Option<overlay::Overlay>,
    blink: Option<Instant>,
    candidate: Option<Candidate>,
    adopted: &'a mut Option<Candidate>,
}

unsafe fn catalog(app: &Application, hwnd: HWND) -> Option<Vec<Pin<'_>>> {
    let owner = app
        .documents
        .iter()
        .find(|d| d.window.0 == hwnd && d.is_alive())?;
    let private = owner.state.force_redaction();
    let mut pins = Vec::new();
    for (i, doc) in app.documents.iter().enumerate() {
        let mut pin = Pin {
            app,
            hwnd: doc.window.0,
            state: &doc.state,
            label: String::new(),
        };
        if !doc.is_alive() || !pin.available(private) || !egress::eligible(pin.state) {
            continue;
        }
        let Some((w, h)) = display_snapshot::dimensions(&doc.state.canvas.borrow(), None) else {
            continue;
        };
        let mut rect = RECT::default();
        if GetWindowRect(doc.window.0, &mut rect).is_err() {
            continue;
        }
        pin.label = format!("#{} · {}×{} · ({}, {})", i + 1, w, h, rect.left, rect.top);
        pins.push(pin);
    }
    let index = pins.iter().position(|p| p.hwnd == hwnd)?;
    pins.swap(0, index);
    Some(pins)
}

pub(in crate::desktop) unsafe fn show(
    app: &Application,
    hwnd: HWND,
    mask: Option<Pixels>,
) -> Result<Option<Candidate>> {
    let stale = || Error::new(E_FAIL, tr("pin-egress-stale"));
    let pins = catalog(app, hwnd).ok_or_else(stale)?;
    let owner = pins[0].state;
    let private = owner.force_redaction();
    let stamp = app.workspace.identity_stamp();
    let workspace = || stamp.matches(&app.workspace);
    let (source, evidence) = Source::capture_document(owner).ok_or_else(stale)?;
    let _guard = file_dialog::Guard::begin(&owner.file_dialog).ok_or_else(stale)?;
    let cancel = Arc::new(Cancel::new());
    let stop = cancel.clone();
    let selection = mask.clone();
    let job = owner
        .pin_ai_worker
        .start_output("otter-image-prepare", move |_| {
            Ok(Delivery((|| {
                let target = Target::discover(&stop)?;
                let main = Picture::capture(source, selection.as_ref(), &stop)?;
                Ok(Change::Opened(Arc::new(target), main))
            })()))
        })?;
    let mut adopted = None;
    let dialog = Dialog {
        pins,
        available: Vec::new(),
        picker: pick::Picker::default(),
        selected: vec![(0, evidence.clone())],
        workspace: &workspace,
        private,
        mask,
        job: Some(job),
        recheck: None,
        cancel,
        target: None,
        pictures: Vec::new(),
        modes: Vec::new(),
        mode: None,
        prompt: Zeroizing::new(String::new()),
        phase: Phase::Draft,
        reviewed: review::Consent::default(),
        view: 0,
        previews: Vec::new(),
        overlay: None,
        blink: None,
        candidate: None,
        adopted: &mut adopted,
    };
    ui::show(
        hwnd,
        dialog,
        tr("pin-ai-title"),
        tr("pin-ai-review"),
        &form::layout(),
    )?;
    if adopted.is_some()
        && (!workspace()
            || !owner.lifetime.owns(hwnd)
            || !evidence.current(owner)
            || owner.force_redaction() != private)
    {
        return Err(stale());
    }
    Ok(adopted)
}

impl Drop for Dialog<'_> {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.picker.cancel();
        self.overlay.take();
    }
}
impl Dialog<'_> {
    fn current(&self) -> bool {
        (self.workspace)()
            && self.selected.iter().all(|(i, e)| {
                let pin = &self.pins[*i];
                (*i == 0 || !pin.state.file_dialog.get()) && pin.current(e, self.private)
            })
    }
    fn slot(&self) -> &WorkerSlot {
        &self.pins[0].state.pin_ai_worker
    }
    fn sensitive(&self, prompt: &str) -> bool {
        self.private
            && (sensitive_review::prompt_requires_mask(prompt)
                || self
                    .selected
                    .iter()
                    .any(|(i, _)| sensitive_review::image_requires_mask(self.pins[*i].state)))
    }
    fn add(&mut self, index: usize) -> Task<()> {
        let target = self.target.as_ref().ok_or(Fault::Denied)?;
        if self.selected.len() > target.caps.max_refs()
            || !target.caps.operations.contains(&Kind::Reference)
            || self.selected.iter().any(|(i, _)| *i == index)
        {
            return Err(Fault::Limit);
        }
        let pin = self.pins.get(index).ok_or(Fault::Changed)?;
        if !pin.available(self.private) || pin.state.file_dialog.get() {
            return Err(Fault::Changed);
        }
        let (source, evidence) = Source::capture_document(pin.state).ok_or(Fault::Changed)?;
        if !pin.current(&evidence, self.private) {
            return Err(Fault::Changed);
        }
        let stop = self.cancel.clone();
        self.job = Some(
            self.slot()
                .start_output("otter-image-reference", move |_| {
                    Ok(Delivery(
                        Picture::capture(source, None, &stop).map(Change::Reference),
                    ))
                })
                .map_err(|_| Fault::Limit)?,
        );
        self.selected.push((index, evidence));
        Ok(())
    }
    fn submit(&mut self) -> Task<()> {
        let target = self.target.clone().ok_or(Fault::Changed)?;
        let kind = self.mode.ok_or(Fault::Invalid)?;
        if !self.current()
            || self.selected.len() != self.pictures.len()
            || !self.reviewed.complete(self.private, self.pictures.len())
            || self.phase != Phase::Review(self.pictures.len() - 1)
        {
            return Err(Fault::Changed);
        }
        if self.sensitive(&self.prompt) {
            return Err(Fault::Denied);
        }
        let input = Input {
            image: self.pictures[0].image.clone(),
            references: self.pictures[1..].iter().map(|p| p.image.clone()).collect(),
            mask: (kind == Kind::Mask).then(|| self.mask.clone()).flatten(),
            prompt: self.prompt.clone(),
            kind,
            reviewed: self.private,
        };
        let stop = self.cancel.clone();
        // Encoding and discovery may take seconds. Require a *fresh* UI-side
        // document and policy check afterwards, immediately before upload.
        let (ready, pending) = mpsc::sync_channel(1);
        let recheck = move || {
            let (approve, approval) = mpsc::sync_channel(1);
            ready.send(approve).is_ok() && approval.recv_timeout(Duration::from_secs(3)).is_ok()
        };
        self.job = Some(
            self.slot()
                .start_output("otter-image-task", move |_| {
                    Ok(Delivery(target.execute(input, &stop, recheck).and_then(
                        |candidate| {
                            let previews = preview::results(&candidate, &stop)?;
                            Ok(Change::Preview(candidate, previews))
                        },
                    )))
                })
                .map_err(|_| Fault::Limit)?,
        );
        self.recheck = Some(pending);
        self.phase = Phase::Running;
        Ok(())
    }
}
