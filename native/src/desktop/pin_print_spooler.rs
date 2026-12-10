//! The printer owns the final DPI. An incomplete GDI document is always aborted.
use super::{image::Image, pin_print_device::Printer, pin_print_raster};
use otter_core::print_page_plan::{Device, Plan, Settings};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::{w, Result, HSTRING, PCWSTR},
    Win32::{
        Foundation::{E_ABORT, E_FAIL},
        Graphics::Gdi::HDC,
        Storage::Xps::*,
        System::SystemInformation::GetLocalTime,
    },
};

struct Document(HDC, bool);
impl Drop for Document {
    fn drop(&mut self) {
        if !self.1 {
            let _ = unsafe { AbortDoc(self.0) };
        }
    }
}
impl Document {
    fn begin(dc: HDC, output: Option<&HSTRING>) -> Result<Self> {
        step(unsafe {
            StartDocW(
                dc,
                &DOCINFOW {
                    cbSize: size_of::<DOCINFOW>() as i32,
                    lpszDocName: w!("Otter"),
                    lpszOutput: output.map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
                    ..Default::default()
                },
            )
        })?;
        Ok(Self(dc, false))
    }
    fn finish(mut self) -> Result<()> {
        step(unsafe { EndDoc(self.0) })?;
        self.1 = true;
        Ok(())
    }
}

fn step(status: i32) -> Result<()> {
    if status > 0 {
        Ok(())
    } else {
        Err(E_FAIL.into())
    }
}

pub(super) fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(E_ABORT.into())
    } else {
        Ok(())
    }
}

pub(super) fn timestamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
    )
}

pub(super) fn output(
    printer: &Printer,
    settings: Settings,
    image: &Image,
    ink: bool,
    output: Option<PathBuf>,
    stop: &AtomicBool,
    expected: Device,
    plan: Plan,
    when: &str,
) -> Result<()> {
    check(stop)?;
    let dc = printer.open(settings)?;
    let geometry = dc.geometry()?;
    // Driver settings may change outside the app while the preview is open.
    if geometry != expected {
        return Err(E_FAIL.into());
    }
    let output = output.map(|path| HSTRING::from(path.as_os_str()));
    check(stop)?;
    let doc = Document::begin(dc.0, output.as_ref())?;
    for (i, page) in plan.pages.iter().enumerate() {
        check(stop)?;
        let pixels = pin_print_raster::paper_slice(image, page.source, ink, stop)?;
        check(stop)?;
        step(unsafe { StartPage(dc.0) })?;
        let label = format!("{} / {} · {when}", i + 1, plan.pages.len());
        pin_print_raster::render_page_to_dc(
            dc.0,
            &pixels,
            page.target,
            plan.footer.map(|r| (r, label.as_str())),
            [geometry.printable.x, geometry.printable.y],
            geometry.dpi[1],
        )?;
        check(stop)?;
        step(unsafe { EndPage(dc.0) })?;
    }
    // Before this point a cancel/failure unwinds into AbortDoc, not EndDoc.
    check(stop)?;
    doc.finish()
}
