//! Dialog controls and UI state updates for the frozen print draft.
use super::pin_egress_dialog::{self as ui, Item};
use super::pin_print_device::Printer;
use crate::ui_text::{format, text as tr};
use otter_core::print_page_plan::{MarginPreset, Orientation, PaginationMode, PaperKind, Settings};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{BN_CLICKED, CBN_SELCHANGE};

pub(super) const PRINTER: u16 = 110;
pub(super) const PAPER: u16 = 111;
pub(super) const ORIENT: u16 = 112;
pub(super) const MODE: u16 = 113;
pub(super) const INK: u16 = 114;
pub(super) const FOOTER: u16 = 115;
pub(super) const PREV: u16 = 116;
pub(super) const NEXT: u16 = 117;
pub(super) const MARGINS: u16 = 118;

pub(super) fn layout() -> [Item; 15] {
    [
        Item::label(201, [274, 33, 140, 10], tr("pin-print-device")),
        Item::combo(PRINTER, [274, 44, 140, 90]),
        Item::label(202, [274, 61, 66, 10], tr("pin-print-paper")),
        Item::label(203, [347, 61, 67, 10], tr("pin-print-orientation")),
        Item::combo(PAPER, [274, 72, 66, 54]),
        Item::combo(ORIENT, [347, 72, 67, 54]),
        Item::label(204, [274, 89, 76, 10], tr("pin-print-paging")),
        Item::label(205, [355, 89, 59, 10], tr("pin-print-margins")),
        Item::combo(MODE, [274, 100, 76, 70]),
        Item::combo(MARGINS, [355, 100, 59, 60]),
        Item::check(INK, [274, 121, 140, 13], tr("pin-print-ink")),
        Item::check(FOOTER, [274, 138, 140, 13], tr("pin-print-footer")),
        Item::button(PREV, [274, 166, 66, 17], tr("pin-print-prev")),
        Item::button(NEXT, [348, 166, 66, 17], tr("pin-print-next")),
        Item::label(206, [12, 214, 224, 12], tr("pin-print-cancel-note")),
    ]
}

pub(super) unsafe fn init(hwnd: HWND, settings: Settings, ink: bool, printers: &[Printer]) {
    ui::options(hwnd, PAPER, ["A4", "Letter"]);
    ui::options(
        hwnd,
        ORIENT,
        [tr("pin-print-portrait"), tr("pin-print-landscape")],
    );
    ui::options(
        hwnd,
        MODE,
        [
            tr("pin-print-smart"),
            tr("pin-print-fit"),
            tr("pin-print-actual"),
        ],
    );
    ui::options(
        hwnd,
        MARGINS,
        [tr("pin-print-normal"), tr("pin-print-narrow")],
    );
    if printers.is_empty() {
        ui::options(hwnd, PRINTER, [tr("pin-print-no-device")]);
    } else {
        ui::options(hwnd, PRINTER, printers.iter().map(|p| &p.name));
    }
    ui::select(
        hwnd,
        PAPER,
        usize::from(settings.paper == PaperKind::Letter),
    );
    ui::select(
        hwnd,
        ORIENT,
        usize::from(settings.orientation == Orientation::Landscape),
    );
    ui::select(
        hwnd,
        MODE,
        match settings.mode {
            PaginationMode::SmartSplit => 0,
            PaginationMode::FitOne => 1,
            PaginationMode::ActualSize => 2,
        },
    );
    ui::select(
        hwnd,
        MARGINS,
        usize::from(settings.margins == MarginPreset::Narrow),
    );
    ui::set_checked(hwnd, INK, ink);
    ui::set_checked(hwnd, FOOTER, settings.footer);
    editable(hwnd, true);
}

pub(super) unsafe fn settings(hwnd: HWND) -> (Settings, bool) {
    let selected = |id| ui::index(hwnd, id).unwrap_or_default();
    let checked = |id| ui::checked(hwnd, id);
    (
        Settings {
            paper: [PaperKind::A4, PaperKind::Letter][selected(PAPER).min(1)],
            orientation: [Orientation::Portrait, Orientation::Landscape][selected(ORIENT).min(1)],
            mode: [
                PaginationMode::SmartSplit,
                PaginationMode::FitOne,
                PaginationMode::ActualSize,
            ][selected(MODE).min(2)],
            margins: [MarginPreset::Normal, MarginPreset::Narrow][selected(MARGINS).min(1)],
            footer: checked(FOOTER),
        },
        checked(INK),
    )
}

pub(super) unsafe fn selected_printer(hwnd: HWND, printers: &[Printer]) -> Option<&Printer> {
    ui::index(hwnd, PRINTER).and_then(|i| printers.get(i))
}

pub(super) fn affects_preview(id: u16, code: u16) -> bool {
    match id {
        PRINTER | PAPER | ORIENT | MODE | MARGINS => code == CBN_SELCHANGE as u16,
        INK | FOOTER => code == BN_CLICKED as u16,
        _ => false,
    }
}

pub(super) unsafe fn preparing(hwnd: HWND) {
    ui::enable(hwnd, ui::ACCEPT, false);
    nav(hwnd, 0, 0);
    ui::redraw(hwnd);
    ui::value(hwnd, ui::STATUS, tr("pin-egress-preparing"));
}

pub(super) unsafe fn ready(hwnd: HWND, first: usize, count: usize, can_print: bool) {
    nav(hwnd, first, count);
    ui::enable(hwnd, ui::ACCEPT, can_print);
    ui::value(
        hwnd,
        ui::STATUS,
        &format("pin-print-page-count", &[("count", (count as u32).into())]),
    );
    ui::redraw(hwnd);
}

pub(super) unsafe fn lock_for_spool(hwnd: HWND) {
    editable(hwnd, false);
    ui::enable(hwnd, ui::ACCEPT, false);
    nav(hwnd, 0, 0);
    ui::value(hwnd, ui::STATUS, tr("pin-print-spooling"));
}

pub(super) unsafe fn spooled(hwnd: HWND, first: usize, count: usize, can_print: bool) {
    editable(hwnd, true);
    nav(hwnd, first, count);
    ui::enable(hwnd, ui::ACCEPT, can_print);
    ui::value(hwnd, ui::STATUS, tr("pin-print-spooled"));
}

pub(super) unsafe fn stale(hwnd: HWND) {
    editable(hwnd, false);
    nav(hwnd, 0, 0);
    ui::enable(hwnd, ui::ACCEPT, false);
    ui::failure(hwnd, tr("pin-egress-stale"));
}

pub(super) unsafe fn failed(
    hwnd: HWND,
    doc: bool,
    can_print: bool,
    page_nav: Option<(usize, usize)>,
) {
    editable(hwnd, doc);
    ui::enable(hwnd, ui::ACCEPT, can_print);
    if let Some((first, total)) = page_nav {
        nav(hwnd, first, total);
    }
    ui::failure(hwnd, tr("pin-print-failure"));
}

pub(super) unsafe fn save_pdf_if_needed(
    hwnd: HWND,
    printers: &[Printer],
) -> windows::core::Result<Option<Option<std::path::PathBuf>>> {
    let Some(printer) = selected_printer(hwnd, printers) else {
        return Ok(None);
    };
    if printer.name.eq_ignore_ascii_case("Microsoft Print to PDF") {
        let Some(path) = super::session_asset_dialog::save_pdf(hwnd, tr("pin-print-pdf"))? else {
            return Ok(None);
        };
        return Ok(Some(Some(path)));
    }
    Ok(Some(None))
}

pub(super) unsafe fn nav(hwnd: HWND, first: usize, total: usize) {
    ui::enable(hwnd, PREV, first > 0);
    ui::enable(hwnd, NEXT, first.saturating_add(2) < total);
}

pub(super) unsafe fn editable(hwnd: HWND, editable: bool) {
    for id in [PRINTER, PAPER, ORIENT, MODE, MARGINS, INK, FOOTER] {
        ui::enable(hwnd, id, editable);
    }
}
