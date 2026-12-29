//! Frozen print preview, confirmed-plan page navigation, and a cancellable spool job.
use super::{
    pin_egress_dialog as ui,
    pin_palette_source::Source,
    pin_print_options as options,
    pin_print_preview_paint::{self as paint, Sheets},
    pin_print_spooler,
    pin_print_work::{self as work, Document, Work},
    popup_frozen_worker::Job,
};
use crate::ui_text::text as tr;
use otter_core::print_page_plan::{Device, Plan, Settings};
use std::{cell::RefCell, path::PathBuf, sync::atomic::Ordering};
use windows::{
    core::Result,
    Win32::{
        Foundation::HWND,
        UI::{Controls::DRAWITEMSTRUCT, WindowsAndMessaging::BN_CLICKED},
    },
};

struct Panel<'a> {
    slot: work::WorkerSlot,
    job: Option<Job<Result<Work>>>,
    document: Option<Document>,
    sheets: Option<Sheets>,
    cached: Option<(Device, Plan, bool)>,
    current: &'a dyn Fn() -> bool,
    desired: Option<usize>,
    pending_output: RefCell<Option<PathBuf>>,
    obsolete: bool,
    printing: bool,
    when: String,
}

pub(super) unsafe fn open(
    hwnd: HWND,
    slot: &work::WorkerSlot,
    source: Source,
    current: &dyn Fn() -> bool,
) -> Result<()> {
    let job = work::freeze(slot, source)?;
    ui::show(
        hwnd,
        Panel {
            slot: slot.clone(),
            job: Some(job),
            document: None,
            sheets: None,
            cached: None,
            current,
            desired: None,
            pending_output: RefCell::new(None),
            obsolete: false,
            printing: false,
            when: pin_print_spooler::timestamp(),
        },
        tr("pin-print-title"),
        tr("pin-print-confirm"),
        &options::layout(),
    )
}

impl Panel<'_> {
    fn has_printer(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|d| !d.printers.is_empty())
    }

    unsafe fn refresh(&mut self, hwnd: HWND, first: usize, replan: bool) {
        self.desired = Some(first);
        if replan {
            self.cached = None;
        }
        self.sheets = None;
        options::preparing(hwnd);
        if let Some(job) = &self.job {
            self.obsolete = true;
            job.cancel.store(true, Ordering::Release);
        }
    }

    unsafe fn start_preview(&mut self, hwnd: HWND, first: usize) -> Result<()> {
        let doc = self.document.as_ref().expect("loaded document");
        let (settings, ink) = options::settings(hwnd);
        let job = if let Some((device, plan, smart)) = &self.cached {
            doc.turn(&self.slot, *device, plan.clone(), *smart, ink, first)?
        } else {
            doc.preview(
                &self.slot,
                ui::index(hwnd, options::PRINTER),
                settings,
                ink,
                first,
            )?
        };
        self.job = Some(job);
        Ok(())
    }

    unsafe fn mark_stale(&mut self, hwnd: HWND) {
        self.job.take();
        self.desired = None;
        self.cached = None;
        *self.pending_output.borrow_mut() = None;
        options::stale(hwnd);
    }

    unsafe fn submit(&mut self, hwnd: HWND) -> Result<()> {
        let output = self.pending_output.borrow_mut().take();
        if !(self.current)() {
            self.mark_stale(hwnd);
            return Ok(());
        }
        let (Some(sheets), Some(doc)) = (&self.sheets, &self.document) else {
            return Ok(());
        };
        let Some(printer) = options::selected_printer(hwnd, &doc.printers).cloned() else {
            return Ok(());
        };
        let (settings, ink) = options::settings(hwnd);
        self.job = Some(doc.spool(
            &self.slot,
            printer,
            sheets,
            settings,
            ink,
            output,
            self.when.clone(),
        )?);
        self.printing = true;
        options::lock_for_spool(hwnd);
        Ok(())
    }
}

impl ui::Panel for Panel<'_> {
    unsafe fn init(&mut self, hwnd: HWND) {
        options::editable(hwnd, false);
        options::preparing(hwnd);
    }

    unsafe fn pre_accept(&self, hwnd: HWND) -> Result<bool> {
        *self.pending_output.borrow_mut() = None;
        let Some(doc) = self
            .document
            .as_ref()
            .filter(|_| !self.printing && (self.current)())
        else {
            return Ok(!(self.current)() || self.printing);
        };
        let Some(output) = options::save_pdf_if_needed(hwnd, &doc.printers)? else {
            return Ok(false);
        };
        *self.pending_output.borrow_mut() = output;
        Ok(true)
    }

    unsafe fn accept_failed(&mut self, hwnd: HWND) {
        *self.pending_output.borrow_mut() = None;
        ui::failure(hwnd, tr("pin-print-failure"));
    }

    unsafe fn command(&mut self, hwnd: HWND, id: u16, code: u16) {
        if self.printing || self.document.is_none() {
            return;
        }
        if !(self.current)() {
            self.mark_stale(hwnd);
            return;
        }
        let clicked = code == BN_CLICKED as u16;
        if id == ui::ACCEPT && clicked {
            if self.submit(hwnd).is_err() {
                ui::failure(hwnd, tr("pin-print-failure"));
            }
        } else if options::affects_preview(id, code) {
            self.refresh(hwnd, 0, true);
        } else if clicked && matches!(id, options::PREV | options::NEXT) {
            if let Some(sheets) = &self.sheets {
                let next = if id == options::PREV {
                    sheets.first.saturating_sub(2)
                } else {
                    sheets.first + 2
                };
                self.refresh(hwnd, next, false);
            }
        }
    }

    unsafe fn tick(&mut self, hwnd: HWND) {
        self.slot.reap();
        if !(self.current)() && !self.printing {
            self.mark_stale(hwnd);
            return;
        }
        if let Some(done) = self.job.as_mut().and_then(Job::poll) {
            self.job = None;
            if !std::mem::take(&mut self.obsolete) {
                match done {
                    Ok(Ok(Work::Frozen(doc))) => {
                        options::init(
                            hwnd,
                            Settings::recommend(doc.image.width, doc.image.height),
                            doc.ink,
                            &doc.printers,
                        );
                        self.document = Some(doc);
                        self.desired = Some(0);
                    }
                    Ok(Ok(Work::Preview(sheets))) => {
                        options::ready(
                            hwnd,
                            sheets.first,
                            sheets.plan.pages.len(),
                            self.has_printer(),
                        );
                        self.cached = Some((sheets.device, sheets.plan.clone(), sheets.smart));
                        self.sheets = Some(sheets);
                    }
                    Ok(Ok(Work::Printed)) => {
                        self.printing = false;
                        if !(self.current)() {
                            self.mark_stale(hwnd);
                            return;
                        }
                        if let Some(sheets) = &self.sheets {
                            options::spooled(
                                hwnd,
                                sheets.first,
                                sheets.plan.pages.len(),
                                self.has_printer(),
                            );
                        }
                    }
                    _ => {
                        self.printing = false;
                        let nav = self.sheets.as_ref().map(|s| (s.first, s.plan.pages.len()));
                        options::failed(
                            hwnd,
                            self.document.is_some(),
                            self.sheets.is_some() && self.has_printer(),
                            nav,
                        );
                    }
                }
            }
        }
        if self.job.is_none() {
            if let Some(first) = self.desired.take() {
                if self.start_preview(hwnd, first).is_err() {
                    ui::failure(hwnd, tr("pin-print-failure"));
                }
            }
        }
    }

    unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        match &self.sheets {
            Some(sheets) => sheets.draw(item, &self.when),
            None => paint::thumbnail(item, None),
        }
    }
}
