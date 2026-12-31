//! Child EDIT synchronization, validation, blind-watermark detection lifecycle, and click
//! actions for `Otter.PrefsWatermarkModal`.
use super::{
    preferences_watermark_modal::{ModalHost, DETECTOR_TIMER, PREVIEW_TIMER},
    preferences_watermark_modal_layout::{WHit, WSlot, COLOR_PRESETS, INV_CHIPS, VIS_CHIPS},
};
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    desktop::{color_dialog, export::watermark::Settings as Mark, watermark_detector},
    stroke_style::Color,
    ui_text::{format as tr_fmt, text},
};
use otter_core::invisible_watermark::{Algorithm, Strength};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

fn key_style(slot: WSlot) -> u32 {
    if matches!(slot, WSlot::InvKey | WSlot::DetKey) {
        ES_PASSWORD as u32
    } else {
        0
    }
}

#[test]
fn export_and_detection_keys_are_password_edits() {
    for slot in WSlot::ALL {
        assert_eq!(
            key_style(slot) != 0,
            matches!(slot, WSlot::InvKey | WSlot::DetKey)
        );
    }
}

impl ModalHost {
    pub(super) unsafe fn init_edits(&mut self, hwnd: HWND) -> windows::core::Result<()> {
        let m = &self.mark;
        let vals = [
            m.pattern.clone(),
            m.size.to_string(),
            m.opacity.to_string(),
            m.angle.to_string(),
            m.step[0].to_string(),
            m.step[1].to_string(),
            m.invisible.pattern.clone(),
            m.invisible.key.clone(),
            m.invisible.key.clone(),
            String::new(),
        ];
        for (i, &slot) in WSlot::ALL.iter().enumerate() {
            let style = if slot == WSlot::DetOut {
                // A real soft-wrapping EDIT supports selection, native copy and
                // vertical scrolling. ES_AUTOHSCROLL would disable wrapping.
                WS_VSCROLL | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_READONLY) as u32)
            } else {
                let align = if slot.is_numeric() {
                    ES_CENTER
                } else {
                    ES_LEFT
                };
                WINDOW_STYLE((ES_AUTOHSCROLL | align) as u32 | key_style(slot))
            };
            let ctl = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                &HSTRING::from(vals[i].as_str()),
                WS_CHILD | WS_TABSTOP | style,
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(slot.id() as usize as _)),
                None,
                None,
            )?;
            let font = if slot.is_numeric() || slot == WSlot::DetOut {
                self.fonts.mono
            } else {
                self.fonts.body
            };
            SendMessageW(
                ctl,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
            if slot != WSlot::DetOut {
                SendMessageW(ctl, 0x00c5, Some(WPARAM(slot.max_chars())), Some(LPARAM(0)));
            }
            self.edits[i] = ctl;
        }
        self.sync_edits(hwnd);
        Ok(())
    }

    pub(super) unsafe fn sync_edits(&self, hwnd: HWND) {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let lay = self.layout(rc);
        for &slot in &WSlot::ALL {
            let ctl = self.edits[slot as usize];
            if ctl.is_invalid() {
                continue;
            }
            if let Some(ep) = lay.edits.iter().find(|e| e.slot == slot) {
                let er = ep.edit_rc;
                let _ = SetWindowPos(
                    ctl,
                    None,
                    er.left,
                    er.top,
                    (er.right - er.left).max(1),
                    (er.bottom - er.top).max(1),
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            } else {
                let _ = ShowWindow(ctl, SW_HIDE);
            }
        }
    }

    unsafe fn read_edit(&self, slot: WSlot) -> String {
        let ctl = self.edits[slot as usize];
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(ctl, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }

    unsafe fn insert_token(&mut self, slot: WSlot, token: &str) {
        let ctl = self.edits[slot as usize];
        if !ctl.is_invalid() {
            let wide = HSTRING::from(token);
            SendMessageW(
                ctl,
                0x00c2,
                Some(WPARAM(1)),
                Some(LPARAM(wide.as_ptr() as isize)),
            );
        }
    }

    // Preview and both commit actions consume the same validated fields. A
    // hidden tile draft must not block selecting a corner or poison its values.
    unsafe fn read_draft(&self) -> Option<Mark> {
        let mut next = self.mark.clone();
        next.pattern = self.read_edit(WSlot::VisPattern);
        next.size = self.read_edit(WSlot::VisSize).trim().parse().ok()?;
        next.opacity = self.read_edit(WSlot::VisOpacity).trim().parse().ok()?;
        if next.position == 0 {
            next.angle = self.read_edit(WSlot::VisAngle).trim().parse().ok()?;
            next.step = [
                self.read_edit(WSlot::VisStepX).trim().parse().ok()?,
                self.read_edit(WSlot::VisStepY).trim().parse().ok()?,
            ];
        }
        next.invisible.pattern = self.read_edit(WSlot::InvPayload);
        next.invisible.key = self.read_edit(WSlot::InvKey);
        next.valid().then_some(next)
    }

    pub(super) unsafe fn refresh_draft(&mut self, hwnd: HWND) {
        self.error.clear();
        let Some(next) = self.read_draft() else {
            self.valid = false;
            let _ = KillTimer(Some(hwnd), PREVIEW_TIMER);
            return;
        };
        self.valid = true;
        self.mark = next;
        if let Some(context) = &mut self.context {
            context.update(&self.mark, self.tab == 1);
            if context.poll() {
                if SetTimer(Some(hwnd), PREVIEW_TIMER, 30, None) == 0 {
                    self.error = text("watermark-lens-unavailable").into();
                }
            } else {
                let _ = KillTimer(Some(hwnd), PREVIEW_TIMER);
            }
        }
    }

    pub(super) unsafe fn poll_preview(&mut self, hwnd: HWND) {
        if self.valid && self.context.as_mut().is_some_and(|context| context.poll()) {
            return;
        }
        let _ = KillTimer(Some(hwnd), PREVIEW_TIMER);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }

    pub(super) unsafe fn confirm(&mut self, hwnd: HWND, save_default: bool) {
        let Some(next) = self.read_draft() else {
            self.error = text("watermark-invalid").into();
            let _ = InvalidateRect(Some(hwnd), None, false);
            return;
        };
        self.mark = next;
        if save_default {
            let Some(context) = &mut self.context else {
                return;
            };
            if let Err(error) = context.save_default(&self.mark) {
                self.error = error;
                let _ = InvalidateRect(Some(hwnd), None, false);
                return;
            }
        }
        self.result = Some(self.mark.clone());
        self.done = true;
        let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
    }

    pub(super) unsafe fn start_detect(&mut self, hwnd: HWND, input: watermark_detector::Input) {
        self.det_payload.clear();
        self.det_meta.clear();
        self.det_ok = false;
        if SetWindowTextW(self.edits[WSlot::DetOut as usize], w!("")).is_err() {
            self.det_status = text("watermark-detect-worker-failed").into();
            return;
        }
        let key = self.read_edit(WSlot::DetKey);
        if SetTimer(Some(hwnd), DETECTOR_TIMER, 50, None) == 0 {
            self.det_status = text("watermark-detect-worker-failed").into();
            return;
        }
        match watermark_detector::Job::start(input, key) {
            Ok(job) => {
                self.det_job = Some(job);
                self.det_status = text("watermark-detect-running").into();
                let _ = EnableWindow(self.edits[WSlot::DetKey as usize], false);
            }
            Err(err) => {
                let _ = KillTimer(Some(hwnd), DETECTOR_TIMER);
                self.det_status = text(err).into();
            }
        }
    }

    pub(super) unsafe fn poll_detect(&mut self, hwnd: HWND) {
        let Some(outcome) = self
            .det_job
            .as_mut()
            .and_then(watermark_detector::Job::poll)
        else {
            return;
        };
        self.det_job = None;
        let _ = KillTimer(Some(hwnd), DETECTOR_TIMER);
        let _ = EnableWindow(self.edits[WSlot::DetKey as usize], true);
        match outcome {
            Ok(Some(hit)) => {
                if SetWindowTextW(
                    self.edits[WSlot::DetOut as usize],
                    &HSTRING::from(hit.payload.as_str()),
                )
                .is_err()
                {
                    self.det_status = text("watermark-detect-worker-failed").into();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    return;
                }
                self.det_ok = true;
                self.det_payload = hit.payload;
                self.det_status = text("watermark-detect-crc-ok").into();
                self.det_meta = tr_fmt(
                    "watermark-detect-meta",
                    &[
                        ("alg", hit.algorithm.code().into()),
                        ("score", format!("{:.1}", hit.confidence * 100.0).into()),
                    ],
                );
            }
            Ok(None) => {
                self.det_status = text("watermark-detect-none-short").into();
            }
            Err(err) => {
                self.det_status = text(err).into();
            }
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }

    pub(super) unsafe fn dispatch_hit(ptr: *mut Self, hwnd: HWND, hit: WHit) {
        if hit != WHit::DetFile {
            return (*ptr).handle_hit(hwnd, hit);
        }
        if (*ptr).det_selecting || (*ptr).det_job.is_some() {
            return;
        }
        // The native picker pumps messages: let the preview timer run without
        // borrowing the sheet across it, and reject a destroyed/replaced owner.
        (*ptr).det_selecting = true;
        let picked = watermark_detector::pick_image_file(hwnd);
        if GetWindowLongPtrW(hwnd, GWLP_USERDATA) != ptr as isize {
            return;
        }
        (*ptr).det_selecting = false;
        if !(*ptr).done {
            if let Some(path) = picked {
                (*ptr).start_detect(hwnd, watermark_detector::Input::File(path));
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }

    unsafe fn handle_hit(&mut self, hwnd: HWND, hit: WHit) {
        match hit {
            WHit::Close | WHit::Cancel => {
                self.done = true;
                let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            }
            WHit::Confirm | WHit::SaveDefault => {
                return self.confirm(hwnd, hit == WHit::SaveDefault)
            }
            WHit::LensEye | WHit::LensXray => self.xray = hit == WHit::LensXray,
            WHit::Tab(i) => {
                self.tab = i.min(2) as u8;
                self.sync_edits(hwnd);
            }
            WHit::VisToggle => self.mark.enabled = !self.mark.enabled,
            WHit::VisChip(i) => {
                if let Some(&tok) = VIS_CHIPS.get(i) {
                    self.insert_token(WSlot::VisPattern, tok);
                }
            }
            WHit::VisPos(i) => {
                self.mark.position = i.min(5) as u8;
                self.sync_edits(hwnd);
            }
            WHit::VisColorPreset(i) => {
                if let Some(&rgb) = COLOR_PRESETS.get(i) {
                    self.mark.rgb = rgb;
                }
            }
            WHit::VisColorCustom => {
                let rgb = self.mark.rgb;
                let cur = Color(
                    ((rgb >> 16) & 0xff) as u8,
                    ((rgb >> 8) & 0xff) as u8,
                    (rgb & 0xff) as u8,
                );
                if let Some(Color(cr, cg, cb)) =
                    color_dialog::choose_for_form(hwnd, cur, &self.skin.form)
                {
                    self.mark.rgb = (u32::from(cr) << 16) | (u32::from(cg) << 8) | u32::from(cb);
                }
            }
            WHit::InvToggle => self.mark.invisible.enabled = !self.mark.invisible.enabled,
            WHit::InvAlg(i) => self.mark.invisible.algorithm = Algorithm::from_index(i),
            WHit::InvStr(i) => {
                if self.mark.invisible.algorithm != Algorithm::Lsb {
                    self.mark.invisible.strength = Strength::from_index(i);
                }
            }
            WHit::InvChip(i) => {
                if let Some(&tok) = INV_CHIPS.get(i) {
                    self.insert_token(WSlot::InvPayload, tok);
                }
            }
            WHit::DetFile => return, // Dispatched before borrowing the sheet.
            WHit::DetClip => {
                if !self.det_selecting && self.det_job.is_none() {
                    self.start_detect(hwnd, watermark_detector::Input::clipboard());
                }
            }
            WHit::DetCopy => {
                if !self.det_payload.is_empty() {
                    watermark_detector::copy_text(hwnd, &self.det_payload);
                }
            }
        }
        if !self.done
            && !matches!(
                hit,
                WHit::DetClip | WHit::DetCopy | WHit::LensEye | WHit::LensXray
            )
        {
            self.refresh_draft(hwnd);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
