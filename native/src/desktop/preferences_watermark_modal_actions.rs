//! Child EDIT synchronization, validation, blind-watermark detection lifecycle, and click
//! actions for `Otter.PrefsWatermarkModal`.
use super::{
    preferences_watermark_modal::{ModalHost, DETECTOR_TIMER},
    preferences_watermark_modal_layout::{
        WHit, WLayout, WSlot, COLOR_PRESETS, INV_CHIPS, VIS_CHIPS,
    },
};
use crate::{
    desktop::{color_dialog, watermark_detector},
    stroke_style::Color,
    ui_text::{format as tr_fmt, text},
};
use otter_core::invisible_watermark::{Algorithm, Strength};
use windows::{
    core::{w, HSTRING},
    Win32::{Foundation::*, Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::*},
};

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
    pub(super) unsafe fn init_edits(&mut self, hwnd: HWND) {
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
        ];
        for (i, &slot) in WSlot::ALL.iter().enumerate() {
            let align = if slot.is_numeric() {
                ES_CENTER
            } else {
                ES_LEFT
            } as u32;
            let Ok(ctl) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                &HSTRING::from(vals[i].as_str()),
                WS_CHILD
                    | WS_TABSTOP
                    | WINDOW_STYLE(ES_AUTOHSCROLL as u32 | align | key_style(slot)),
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(slot.id() as usize as _)),
                None,
                None,
            ) else {
                continue;
            };
            let font = if slot.is_numeric() {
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
            SendMessageW(ctl, 0x00c5, Some(WPARAM(slot.max_chars())), Some(LPARAM(0)));
            self.edits[i] = ctl;
        }
        self.sync_edits(hwnd);
    }

    pub(super) unsafe fn sync_edits(&self, hwnd: HWND) {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let lay = WLayout::compute(self.tab, &self.mark, rc, self.dpi);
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

    pub(super) unsafe fn sync_live_from_edits(&mut self, changed: WSlot) {
        match changed {
            WSlot::VisPattern => self.mark.pattern = self.read_edit(WSlot::VisPattern),
            WSlot::VisSize => {
                if let Ok(v) = self.read_edit(WSlot::VisSize).trim().parse::<u8>() {
                    if (8..=96).contains(&v) {
                        self.mark.size = v;
                    }
                }
            }
            WSlot::VisOpacity => {
                if let Ok(v) = self.read_edit(WSlot::VisOpacity).trim().parse::<u8>() {
                    if (5..=80).contains(&v) {
                        self.mark.opacity = v;
                    }
                }
            }
            WSlot::VisAngle => {
                if let Ok(v) = self.read_edit(WSlot::VisAngle).trim().parse::<i16>() {
                    if (-45..=45).contains(&v) {
                        self.mark.angle = v;
                    }
                }
            }
            WSlot::VisStepX => {
                if let Ok(v) = self.read_edit(WSlot::VisStepX).trim().parse::<u32>() {
                    if (48..=1_000_000).contains(&v) {
                        self.mark.step[0] = v;
                    }
                }
            }
            WSlot::VisStepY => {
                if let Ok(v) = self.read_edit(WSlot::VisStepY).trim().parse::<u32>() {
                    if (48..=1_000_000).contains(&v) {
                        self.mark.step[1] = v;
                    }
                }
            }
            WSlot::InvPayload => self.mark.invisible.pattern = self.read_edit(WSlot::InvPayload),
            WSlot::InvKey => self.mark.invisible.key = self.read_edit(WSlot::InvKey),
            WSlot::DetKey => {}
        }
    }

    pub(super) unsafe fn confirm(&mut self, hwnd: HWND) {
        let mut next = self.mark.clone();
        next.pattern = self.read_edit(WSlot::VisPattern);
        let parse_u8 = |s: String| s.trim().parse::<u8>().ok();
        let parse_i16 = |s: String| s.trim().parse::<i16>().ok();
        let parse_u32 = |s: String| s.trim().parse::<u32>().ok();
        let tile = next.position == 0;
        let (Some(sz), Some(op), Some(ang), Some(sx), Some(sy)) = (
            parse_u8(self.read_edit(WSlot::VisSize)),
            parse_u8(self.read_edit(WSlot::VisOpacity)),
            if tile {
                parse_i16(self.read_edit(WSlot::VisAngle))
            } else {
                Some(next.angle)
            },
            if tile {
                parse_u32(self.read_edit(WSlot::VisStepX))
            } else {
                Some(next.step[0])
            },
            if tile {
                parse_u32(self.read_edit(WSlot::VisStepY))
            } else {
                Some(next.step[1])
            },
        ) else {
            self.error = text("watermark-invalid").into();
            let _ = InvalidateRect(Some(hwnd), None, false);
            return;
        };
        next.size = sz;
        next.opacity = op;
        next.angle = ang;
        next.step = [sx, sy];
        next.invisible.pattern = self.read_edit(WSlot::InvPayload);
        next.invisible.key = self.read_edit(WSlot::InvKey);
        if !next.valid() {
            self.error = text("watermark-invalid").into();
            let _ = InvalidateRect(Some(hwnd), None, false);
            return;
        }
        self.result = Some(next);
        self.done = true;
        let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
    }

    unsafe fn start_detect(&mut self, hwnd: HWND, input: watermark_detector::Input) {
        self.det_payload.clear();
        self.det_meta.clear();
        self.det_ok = false;
        let key = self.read_edit(WSlot::DetKey);
        if SetTimer(Some(hwnd), DETECTOR_TIMER, 50, None) == 0 {
            self.det_status = text("watermark-detect-worker-failed").into();
            return;
        }
        match watermark_detector::Job::start(input, key) {
            Ok(job) => {
                self.det_job = Some(job);
                self.det_status = text("watermark-detect-running").into();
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
        match outcome {
            Ok(Some(hit)) => {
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

    pub(super) unsafe fn handle_hit(&mut self, hwnd: HWND, hit: WHit) {
        match hit {
            WHit::Close | WHit::Cancel => {
                self.done = true;
                let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            }
            WHit::Confirm => self.confirm(hwnd),
            WHit::Tab(i) => {
                self.tab = i.min(2) as u8;
                self.error.clear();
                self.sync_edits(hwnd);
            }
            WHit::VisToggle => self.mark.enabled = !self.mark.enabled,
            WHit::VisChip(i) => {
                if let Some(&tok) = VIS_CHIPS.get(i) {
                    self.insert_token(WSlot::VisPattern, tok);
                    self.mark.pattern = self.read_edit(WSlot::VisPattern);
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
                    self.mark.invisible.pattern = self.read_edit(WSlot::InvPayload);
                }
            }
            WHit::DetFile => {
                if !self.det_selecting && self.det_job.is_none() {
                    self.det_selecting = true;
                    let picked = watermark_detector::pick_image_file(hwnd);
                    self.det_selecting = false;
                    if self.done || !IsWindow(Some(hwnd)).as_bool() {
                        return;
                    }
                    if let Some(path) = picked {
                        self.start_detect(hwnd, watermark_detector::Input::File(path));
                    }
                }
            }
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
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
