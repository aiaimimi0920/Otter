//! Winspool discovery and actual device geometry; no printer API runs on the UI thread.
use otter_core::print_page_plan::{Device, Orientation, PaperKind, Rect, Settings};
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, GetDeviceCaps, DEVMODEW, DMPAPER_A4, DMPAPER_LETTER, DM_FORMNAME,
    DM_IN_BUFFER, DM_ORIENTATION, DM_OUT_BUFFER, DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH,
    GET_DEVICE_CAPS_INDEX, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX,
    PHYSICALOFFSETY, PHYSICALWIDTH, VERTRES,
};
use windows::Win32::Graphics::Printing::*;

#[derive(Clone)]
pub(super) struct Printer {
    pub name: String,
    device: Vec<u16>,
}

pub(super) fn enumerate() -> Result<Vec<Printer>> {
    let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let (mut bytes, mut count) = (0, 0);
    unsafe {
        let _ = EnumPrintersW(flags, PCWSTR::null(), 4, None, &mut bytes, &mut count);
        if bytes == 0 {
            return Ok(Vec::new());
        }
        if bytes > 1024 * 1024 {
            return Err(E_INVALIDARG.into());
        }
        let mut buffer = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        let raw = std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), bytes as usize);
        EnumPrintersW(flags, PCWSTR::null(), 4, Some(raw), &mut bytes, &mut count)?;
        if count as usize > raw.len() / size_of::<PRINTER_INFO_4W>() {
            return Err(E_FAIL.into());
        }
        let base = raw.as_ptr() as usize;
        let printers =
            std::slice::from_raw_parts(raw.as_ptr().cast::<PRINTER_INFO_4W>(), count as usize);
        let mut result = Vec::new();
        for p in printers.iter().take(64) {
            let ptr = p.pPrinterName.0 as usize;
            if ptr < base || ptr >= base + raw.len() || ptr % 2 != 0 {
                continue;
            }
            let tail = std::slice::from_raw_parts(p.pPrinterName.0, (base + raw.len() - ptr) / 2);
            if let Some(n) = tail.iter().take(1024).position(|&x| x == 0) {
                let name = String::from_utf16_lossy(&tail[..n]);
                if !name.is_empty() {
                    result.push(Printer {
                        name,
                        device: tail[..=n].to_vec(),
                    });
                }
            }
        }
        let mut n = 0;
        let _ = GetDefaultPrinterW(None, &mut n);
        if (1..=1024).contains(&n) {
            let mut default = vec![0u16; n as usize];
            if GetDefaultPrinterW(Some(windows::core::PWSTR(default.as_mut_ptr())), &mut n)
                .as_bool()
            {
                // Normally one match. Keep spooler order even for duplicate names.
                let mut front = 0;
                for i in 0..result.len() {
                    if result[i].device == default {
                        result[front..=i].rotate_right(1);
                        front += 1;
                    }
                }
            }
        }
        Ok(result)
    }
}

struct PrinterHandle(PRINTER_HANDLE);
impl Drop for PrinterHandle {
    fn drop(&mut self) {
        let _ = unsafe { ClosePrinter(self.0) };
    }
}

pub(super) struct PrinterDc(pub(super) HDC);
impl Drop for PrinterDc {
    fn drop(&mut self) {
        let _ = unsafe { DeleteDC(self.0) };
    }
}

impl Printer {
    pub(super) fn open(&self, settings: Settings) -> Result<PrinterDc> {
        unsafe {
            let name = PCWSTR(self.device.as_ptr());
            let mut printer = PRINTER_HANDLE::default();
            OpenPrinterW(name, &mut printer, None)?;
            let printer = PrinterHandle(printer);
            let bytes = DocumentPropertiesW(None, printer.0, name, None, None, 0);
            if bytes < size_of::<DEVMODEW>() as i32 || bytes > 256 * 1024 {
                return Err(E_FAIL.into());
            }
            // Drivers append opaque private bytes, aligned to the fixed DEVMODEW header.
            let n = (bytes as usize).div_ceil(size_of::<DEVMODEW>());
            let mut input = vec![DEVMODEW::default(); n];
            let mode = input.as_mut_ptr();
            if DocumentPropertiesW(None, printer.0, name, Some(mode), None, DM_OUT_BUFFER.0) != 1 {
                return Err(E_FAIL.into());
            }
            let header = &mut *mode;
            if usize::from(header.dmSize) < size_of::<DEVMODEW>()
                || u32::from(header.dmSize) + u32::from(header.dmDriverExtra) > bytes as u32
            {
                return Err(E_FAIL.into());
            }
            header.dmFields = (header.dmFields & !(DM_PAPERLENGTH | DM_PAPERWIDTH | DM_FORMNAME))
                | DM_PAPERSIZE
                | DM_ORIENTATION;
            let fields = &mut header.Anonymous1.Anonymous1;
            let paper = match settings.paper {
                PaperKind::A4 => DMPAPER_A4,
                PaperKind::Letter => DMPAPER_LETTER,
            } as i16;
            let orientation = if settings.orientation == Orientation::Portrait {
                1
            } else {
                2
            };
            fields.dmPaperSize = paper;
            fields.dmOrientation = orientation;
            let mut output = vec![DEVMODEW::default(); n];
            let out = output.as_mut_ptr();
            if DocumentPropertiesW(
                None,
                printer.0,
                name,
                Some(out),
                Some(mode),
                (DM_IN_BUFFER | DM_OUT_BUFFER).0,
            ) != 1
                || (*out).Anonymous1.Anonymous1.dmPaperSize != paper
                || (*out).Anonymous1.Anonymous1.dmOrientation != orientation
            {
                return Err(E_FAIL.into());
            }
            let dc = CreateDCW(w!("WINSPOOL"), name, PCWSTR::null(), Some(out));
            if dc.is_invalid() {
                return Err(Error::from_win32());
            }
            Ok(PrinterDc(dc))
        }
    }
}

impl PrinterDc {
    pub(super) fn geometry(&self) -> Result<Device> {
        let caps = |index: GET_DEVICE_CAPS_INDEX| {
            u32::try_from(unsafe { GetDeviceCaps(Some(self.0), index) })
                .map_err(|_| Error::from(E_FAIL))
        };
        Ok(Device {
            dpi: [caps(LOGPIXELSX)?, caps(LOGPIXELSY)?],
            paper: [caps(PHYSICALWIDTH)?, caps(PHYSICALHEIGHT)?],
            printable: Rect {
                x: caps(PHYSICALOFFSETX)?,
                y: caps(PHYSICALOFFSETY)?,
                w: caps(HORZRES)?,
                h: caps(VERTRES)?,
            },
        })
    }
}
