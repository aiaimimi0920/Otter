//! Invisible-watermark preview lens (Normal vs ×32 residual diagnostic) and detector subtab actions.
use super::{label, read_field, tpl::*, Mark};
use crate::{
    desktop::{export::preview_surface::lens::Outcome, modal_shell, watermark_detector},
    ui_text::{format as tr_fmt, text as tr},
};
use otter_core::invisible_watermark::{Algorithm, Strength};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Gdi::InvalidateRect,
    UI::{
        Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT},
        Input::KeyboardAndMouse::EnableWindow,
        WindowsAndMessaging::*,
    },
};

pub(super) unsafe fn insert_token(h: HWND, edit_id: i32, token: &str) {
    let cur = read_field(h, edit_id);
    let sep = if cur.is_empty() || cur.ends_with(' ') || cur.ends_with('|') {
        ""
    } else {
        " "
    };
    let next = format!("{cur}{sep}{token}");
    let _ = label(h, edit_id, &next);
    let _ = SendDlgItemMessageW(
        h,
        edit_id,
        0x00B1, // EM_SETSEL
        windows::Win32::Foundation::WPARAM(next.encode_utf16().count()),
        windows::Win32::Foundation::LPARAM(next.encode_utf16().count() as isize),
    );
}

pub(super) fn lens_labels(
    preview: &super::super::worker::Preview,
    enabled: bool,
    valid: bool,
    xray: bool,
) -> (String, String) {
    let status = if !valid {
        "watermark-invalid"
    } else if !enabled {
        "watermark-lens-disabled"
    } else {
        match preview.diagnostic.as_ref() {
            Some(Outcome::Ready { hit, psnr, .. }) => {
                let status = if !xray {
                    tr("watermark-lens-reference").into()
                } else if let Some(hit) = hit {
                    tr_fmt(
                        "watermark-lens-check",
                        &[
                            ("alg", hit.algorithm.code().into()),
                            ("payload", hit.payload.clone().into()),
                        ],
                    )
                } else {
                    tr("watermark-detect-none-short").into()
                };
                let quality = tr_fmt(
                    "watermark-lens-psnr",
                    &[("value", format!("{psnr:.1}").into())],
                );
                return (status, quality);
            }
            Some(Outcome::TooSmall) => "watermark-lens-too-small",
            Some(Outcome::Invalid) => "watermark-lens-invalid",
            None if matches!(preview.result, Some(Err(_))) => "watermark-lens-unavailable",
            None => "watermark-lens-pending",
        }
    };
    (tr(status).into(), String::new())
}

pub(super) unsafe fn init_detector(h: HWND) -> windows::core::Result<()> {
    SendDlgItemMessageW(h, DET_KEY, EM_SETLIMITTEXT, WPARAM(128), LPARAM(0));
    modal_shell::field::set_terminal(GetDlgItem(Some(h), DET_OUT)?)?;
    let _ = EnableWindow(GetDlgItem(Some(h), DET_COPY)?, false);
    Ok(())
}

pub(super) unsafe fn handle_subtab_command(
    h: HWND,
    id: i32,
    mark: &mut Mark,
    xray: &mut bool,
) -> bool {
    match id {
        INV_SWITCH => {
            mark.invisible.enabled = !mark.invisible.enabled;
            true
        }
        INV_ALG_DCT | INV_ALG_DWT | INV_ALG_LSB => {
            mark.invisible.algorithm = Algorithm::from_index((id - INV_ALG_DCT) as usize);
            let freq = mark.invisible.algorithm != Algorithm::Lsb;
            for sid in INV_STR_BASE..INV_STR_BASE + 3 {
                if let Ok(btn) = GetDlgItem(Some(h), sid) {
                    let _ = EnableWindow(btn, freq);
                    let _ = InvalidateRect(Some(btn), None, false);
                }
            }
            true
        }
        id if (INV_STR_BASE..INV_STR_BASE + 3).contains(&id) => {
            mark.invisible.strength = Strength::from_index((id - INV_STR_BASE) as usize);
            true
        }
        INV_CHIP_DATE => {
            insert_token(h, INV_PAYLOAD, "{date}");
            mark.invisible.pattern = read_field(h, INV_PAYLOAD);
            true
        }
        INV_CHIP_TIME => {
            insert_token(h, INV_PAYLOAD, "{time}");
            mark.invisible.pattern = read_field(h, INV_PAYLOAD);
            true
        }
        INV_LENS_EYE | INV_LENS_XRAY => {
            *xray = id == INV_LENS_XRAY;
            true
        }
        _ => false,
    }
}

pub(super) const DETECTOR_TIMER: usize = 34;

#[derive(Default)]
pub(super) struct Detector {
    job: Option<watermark_detector::Job>,
    detected: String,
    selecting: bool,
}

impl Detector {
    pub(super) fn begin_selection(&mut self) -> bool {
        if self.selecting || self.job.is_some() {
            return false;
        }
        self.selecting = true;
        true
    }

    pub(super) unsafe fn complete_selection(
        &mut self,
        h: HWND,
        input: Option<watermark_detector::Input>,
        key: String,
    ) {
        self.selecting = false;
        let Some(input) = input else { return };
        self.detected.clear();
        if SetTimer(Some(h), DETECTOR_TIMER, 50, None) == 0 {
            self.display(h, "watermark-detect-worker-failed", "");
            return;
        }
        match watermark_detector::Job::start(input, key) {
            Ok(job) => {
                self.job = Some(job);
                self.display(h, "watermark-detect-running", "");
                detector_inputs(h, false);
            }
            Err(error) => {
                let _ = KillTimer(Some(h), DETECTOR_TIMER);
                self.display(h, error, "");
            }
        }
    }

    unsafe fn display(&mut self, h: HWND, status: &str, meta: &str) {
        let _ = label(h, DET_STATUS, tr(status));
        let _ = label(h, DET_META, meta);
        let _ = label(h, DET_OUT, &self.detected);
        if let Ok(copy_btn) = GetDlgItem(Some(h), DET_COPY) {
            let _ = EnableWindow(copy_btn, !self.detected.is_empty());
            let _ = InvalidateRect(Some(copy_btn), None, false);
        }
    }

    pub(super) unsafe fn poll(&mut self, h: HWND) {
        let Some(result) = self.job.as_mut().and_then(watermark_detector::Job::poll) else {
            return;
        };
        self.job = None;
        let _ = KillTimer(Some(h), DETECTOR_TIMER);
        let (status, meta) = match result {
            Ok(Some(hit)) => {
                self.detected = hit.payload;
                (
                    "watermark-detect-crc-ok",
                    tr_fmt(
                        "watermark-detect-meta",
                        &[
                            ("alg", hit.algorithm.code().into()),
                            ("score", format!("{:.1}", hit.confidence * 100.0).into()),
                        ],
                    ),
                )
            }
            Ok(None) => ("watermark-detect-none-short", String::new()),
            Err(error) => (error, String::new()),
        };
        self.display(h, status, &meta);
        detector_inputs(h, true);
    }

    pub(super) unsafe fn copy(&self, h: HWND) {
        watermark_detector::copy_text(h, &self.detected);
    }
}

unsafe fn detector_inputs(h: HWND, enabled: bool) {
    for id in [DET_KEY, DET_CLIP, DET_FILE] {
        if let Ok(control) = GetDlgItem(Some(h), id) {
            let _ = EnableWindow(control, enabled);
            let _ = InvalidateRect(Some(control), None, false);
        }
    }
}

pub(super) unsafe fn draw_detector_button(item: &DRAWITEMSTRUCT) -> bool {
    use modal_shell::controls::Style;
    let (style, backdrop) = match item.CtlID as i32 {
        DET_FILE => (Style::Primary, modal_shell::BG_CARD),
        DET_CLIP | DET_COPY => (Style::Ghost, modal_shell::BG_CARD),
        id if id == IDCANCEL.0 => (Style::Ghost, modal_shell::BG_FOOTER),
        _ => return false,
    };
    modal_shell::controls::draw(item, style, backdrop);
    true
}
