//! Holds one flattened document and bounds background preparation, preview and spool work.
use super::{
    image::Image,
    pin_palette_source::Source,
    pin_print_device::{self, Printer},
    pin_print_preview_paint::{fit, Sheets},
    pin_print_raster, pin_print_spooler,
    popup_frozen_worker::{Job, Slot},
};
use otter_core::{
    print_ink_saver,
    print_page_plan::{self, Device, PaginationMode, Plan, Rect, Settings},
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::core::{Error, Result};
use windows::Win32::Foundation::E_FAIL;

pub(super) struct Document {
    pub image: Image,
    pub printers: Vec<Printer>,
    pub ink: bool,
}
pub(super) enum Work {
    Frozen(Document),
    Preview(Sheets),
    Printed,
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
    ) -> std::sync::Arc<AtomicBool> {
        self.0.retire_gated(Ok(Work::Printed), gate)
    }
}

pub(super) fn freeze(slot: &WorkerSlot, source: Source) -> Result<Job<Result<Work>>> {
    slot.0.start_output("otter-print-prepare", move |stop| {
        let image = source.compose(stop)?;
        let [w, h] = fit([image.width, image.height], [256; 2]);
        let sample = pin_print_raster::sample(
            &image,
            Rect {
                x: 0,
                y: 0,
                w: image.width,
                h: image.height,
            },
            w,
            h,
            false,
            stop,
        )?;
        let ink = print_ink_saver::detect_dark_dominant(&sample.pixels, w, h);
        Ok(Work::Frozen(Document {
            image,
            ink,
            printers: pin_print_device::enumerate()?,
        }))
    })
}

pub(super) fn build_sheets(
    image: &Image,
    printer: Option<&Printer>,
    settings: Settings,
    ink: bool,
    first: usize,
    stop: &AtomicBool,
) -> Result<Sheets> {
    pin_print_spooler::check(stop)?;
    let device = match printer {
        Some(printer) => printer.open(settings)?.geometry()?,
        None => Device::nominal(settings, [300; 2]),
    };
    let plan = print_page_plan::plan(
        [image.width, image.height],
        &image.pixels,
        settings,
        device,
        || stop.load(Ordering::Acquire),
    )
    .map_err(|e| Error::new(E_FAIL, format!("{e:?}")))?;
    render_sheets(
        image,
        device,
        plan,
        settings.mode == PaginationMode::SmartSplit,
        ink,
        first,
        stop,
    )
}

pub(super) fn render_sheets(
    image: &Image,
    device: Device,
    plan: Plan,
    smart: bool,
    ink: bool,
    first: usize,
    stop: &AtomicBool,
) -> Result<Sheets> {
    let first = first.min((plan.pages.len() - 1) / 2 * 2);
    let mut previews = Vec::with_capacity(2);
    for page in plan.pages.iter().skip(first).take(2) {
        let [w, h] = fit([page.target.w, page.target.h], [384, 576]);
        previews.push(pin_print_raster::sample(
            image,
            page.source,
            w,
            h,
            ink,
            stop,
        )?);
    }
    Ok(Sheets::new(device, plan, first, smart, previews))
}

impl Document {
    pub(super) fn preview(
        &self,
        slot: &WorkerSlot,
        printer: Option<usize>,
        settings: Settings,
        ink: bool,
        first: usize,
    ) -> Result<Job<Result<Work>>> {
        let printer = printer.and_then(|i| self.printers.get(i)).cloned();
        let image = self.image.clone();
        slot.0.start_output("otter-print-preview", move |stop| {
            build_sheets(&image, printer.as_ref(), settings, ink, first, stop).map(Work::Preview)
        })
    }

    pub(super) fn turn(
        &self,
        slot: &WorkerSlot,
        device: Device,
        plan: Plan,
        smart: bool,
        ink: bool,
        first: usize,
    ) -> Result<Job<Result<Work>>> {
        let image = self.image.clone();
        slot.0.start_output("otter-print-turn", move |stop| {
            render_sheets(&image, device, plan, smart, ink, first, stop).map(Work::Preview)
        })
    }

    pub(super) fn spool(
        &self,
        slot: &WorkerSlot,
        printer: Printer,
        sheets: &Sheets,
        settings: Settings,
        ink: bool,
        output: Option<PathBuf>,
        when: String,
    ) -> Result<Job<Result<Work>>> {
        let (image, plan, device) = (self.image.clone(), sheets.plan.clone(), sheets.device);
        slot.0.start_output("otter-print-spool", move |stop| {
            pin_print_spooler::output(
                &printer, settings, &image, ink, output, stop, device, plan, &when,
            )?;
            Ok(Work::Printed)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pin_print_turn_reuses_confirmed_plan_for_page_window() {
        let image = Image {
            width: 24,
            height: 48,
            pixels: [240, 240, 240, 255].repeat(24 * 48).into(),
        };
        let device = Device {
            dpi: [300, 300],
            paper: [2480, 3508],
            printable: Rect {
                x: 100,
                y: 100,
                w: 2280,
                h: 3308,
            },
        };
        let plan = print_page_plan::plan(
            [image.width, image.height],
            &image.pixels,
            Settings {
                mode: PaginationMode::FitOne,
                ..Settings::recommend(image.width, image.height)
            },
            device,
            || false,
        )
        .unwrap();
        let turned = render_sheets(
            &image,
            device,
            plan,
            false,
            false,
            0,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(turned.first, 0);
        assert_eq!(turned.plan.pages.len(), 1);
    }
}
