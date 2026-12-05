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
    detected: &mut String,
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
        _ => detector_command(h, id, detected),
    }
}

pub(super) unsafe fn detector_command(h: HWND, id: i32, detected: &mut String) -> bool {
    match id {
        DET_FILE | DET_CLIP => {
            let key = read_field(h, DET_KEY);
            let hit = if id == DET_FILE {
                let Some(path) = watermark_detector::pick_image_file(h) else {
                    return true;
                };
                watermark_detector::detect_path(&path, &key)
            } else {
                watermark_detector::detect_clipboard(h, &key)
            };
            let (status, meta) = if let Some(hit) = hit {
                *detected = hit.payload;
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
            } else {
                detected.clear();
                ("watermark-detect-none-short", String::new())
            };
            let _ = label(h, DET_STATUS, tr(status));
            let _ = label(h, DET_META, &meta);
            let _ = label(h, DET_OUT, detected);
            if let Ok(copy_btn) = GetDlgItem(Some(h), DET_COPY) {
                let _ = EnableWindow(copy_btn, !detected.is_empty());
                let _ = InvalidateRect(Some(copy_btn), None, false);
            }
            true
        }
        DET_COPY => {
            watermark_detector::copy_text(h, detected);
            true
        }
        _ => false,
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
