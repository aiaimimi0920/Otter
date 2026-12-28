//! Range sliders, dynamic visibility, and click/drag event dispatch for Collapsible Beautify Frame.
use super::*;
use crate::app_settings_document::{MAX_PADDING, MAX_RADIUS, MAX_STRENGTH};
use crate::desktop::{
    modal_shell::BG_CARD,
    modal_slider::{RangeSlider, SLIDER_CHANGED},
};
use crate::ui_text::format as tr_fmt;
use windows::Win32::UI::WindowsAndMessaging::BN_CLICKED;

pub(super) struct Sliders {
    pub(super) padding: RangeSlider,
    pub(super) radius: RangeSlider,
    pub(super) shadow: RangeSlider,
}

impl Controls {
    pub(in super::super) unsafe fn initialize(&mut self, h: HWND) -> Result<()> {
        let sliders = Sliders {
            padding: RangeSlider::create_dlu(
                h,
                [16, 184, 58, 11],
                PADDING,
                0,
                MAX_PADDING,
                self.padding as i32,
                BG_CARD,
            )?,
            radius: RangeSlider::create_dlu(
                h,
                [81, 184, 58, 11],
                RADIUS,
                0,
                MAX_RADIUS,
                self.radius as i32,
                BG_CARD,
            )?,
            shadow: RangeSlider::create_dlu(
                h,
                [146, 184, 58, 11],
                SHADOW_SLIDER,
                0,
                MAX_STRENGTH,
                i32::from(self.strength),
                BG_CARD,
            )?,
        };
        self.sliders = Some(sliders);
        for (i, slot) in self.presets.slots.iter().take(6).enumerate() {
            let _ = label(h, PRESET_BASE + i as i32, &slot.display_label());
        }
        self.sync_labels(h)?;
        Ok(())
    }

    unsafe fn sync_sliders(&self, h: HWND) {
        if let Some(sl) = &self.sliders {
            sl.padding.set_value(self.padding as i32);
            sl.radius.set_value(self.radius as i32);
            sl.shadow.set_value(i32::from(self.strength));
        }
        let _ = self.sync_labels(h);
    }

    pub(in super::super) unsafe fn sync_labels(&self, h: HWND) -> Result<()> {
        label(
            h,
            PADDING_LABEL,
            &tr_fmt(
                "beautify-padding",
                &[("value", self.padding.to_string().into())],
            ),
        )?;
        label(
            h,
            RADIUS_LABEL,
            &tr_fmt(
                "beautify-radius",
                &[("value", self.radius.to_string().into())],
            ),
        )?;
        label(
            h,
            SHADOW_LABEL,
            &tr_fmt(
                "beautify-shadow-strength",
                &[("value", self.strength.to_string().into())],
            ),
        )?;
        Ok(())
    }

    pub(in super::super) unsafe fn relayout(
        &self,
        h: HWND,
        card_y: i32,
        on: bool,
        custom_bg: bool,
    ) {
        use super::super::layout::{place_dlu, place_hwnd_dlu, ACTION_H, BEAUTIFY_HEADER_H};
        let row_y = card_y + (BEAUTIFY_HEADER_H - ACTION_H) / 2;
        place_dlu(h, TOGGLE, 16, row_y, 116, ACTION_H, true);
        place_dlu(
            h,
            super::super::remember::ID,
            136,
            row_y,
            68,
            ACTION_H,
            true,
        );
        place_dlu(h, NOTE, 0, 0, 0, 0, false);

        let body_y = card_y + BEAUTIFY_HEADER_H;
        let sy = body_y + 4;
        place_dlu(h, BACKGROUND_LABEL, 16, sy + 2, 72, 11, on);
        place_dlu(h, FIRST_COLOR, 120, sy, 16, 14, on && custom_bg);
        place_dlu(h, LAST_COLOR, 139, sy, 16, 14, on && custom_bg);
        place_dlu(h, BG_BASE + 9, 160, sy, 44, 14, on);
        for i in 0..9 {
            place_dlu(h, BG_BASE + i, 16 + i * 21, sy + 16, 19, 15, on);
        }

        let ry = body_y + 37;
        place_dlu(h, RATIO_LABEL, 16, ry, 188, 10, on);
        let rx = [(17, 38), (57, 35), (94, 35), (131, 35), (168, 35)];
        for (i, (x, w)) in rx.into_iter().enumerate() {
            place_dlu(h, RATIO_BASE + i as i32, x, ry + 12, w, 14, on);
        }
        let py = body_y + 68;
        place_dlu(h, PADDING_LABEL, 16, py, 58, 11, on);
        place_dlu(h, RADIUS_LABEL, 81, py, 58, 11, on);
        place_dlu(h, SHADOW_LABEL, 146, py, 58, 11, on);

        if let Some(sl) = &self.sliders {
            place_hwnd_dlu(h, sl.padding.hwnd(), 16, py + 11, 58, 11, on);
            place_hwnd_dlu(h, sl.radius.hwnd(), 81, py + 11, 58, 11, on);
            place_hwnd_dlu(h, sl.shadow.hwnd(), 146, py + 11, 58, 11, on);
            sl.padding.set_visible(on);
            sl.radius.set_visible(on);
            sl.shadow.set_visible(on);
        }

        let hy = body_y + 94;
        place_dlu(h, HEADER_BASE, 17, hy, 60, 13, on);
        place_dlu(h, HEADER_BASE + 1, 80, hy, 60, 13, on);
        place_dlu(h, HEADER_BASE + 2, 143, hy, 60, 13, on);

        let pry = body_y + 111;
        let count = self.presets.slots.len().clamp(1, 6) as i32;
        let gap = 2;
        let cw = (186 - gap * (count - 1)) / count;
        for i in 0..6 {
            let show = on && i < count;
            place_dlu(h, PRESET_BASE + i, 17 + i * (cw + gap), pry, cw, 13, show);
        }
        place_dlu(h, AUTO_BALANCE, 16, body_y + 127, 130, 14, on);
    }

    pub(in super::super) unsafe fn event(&mut self, h: HWND, id: i32, notify: u16) -> bool {
        if notify == SLIDER_CHANGED {
            let Some(sl) = &self.sliders else {
                return false;
            };
            match id {
                PADDING => self.padding = sl.padding.value().clamp(0, MAX_PADDING) as u32,
                RADIUS => self.radius = sl.radius.value().clamp(0, MAX_RADIUS) as u32,
                SHADOW_SLIDER => self.strength = sl.shadow.value().clamp(0, MAX_STRENGTH) as u8,
                _ => return false,
            }
            self.enabled = true;
            let _ = self.sync_labels(h);
            return true;
        }
        if notify != BN_CLICKED as u16 {
            return false;
        }
        match id {
            TOGGLE => {
                self.enabled = !self.enabled;
                true
            }
            AUTO_BALANCE => {
                self.auto_balance = !self.auto_balance;
                self.enabled = true;
                true
            }
            id if (PRESET_BASE..PRESET_BASE + 6).contains(&id) => {
                let idx = (id - PRESET_BASE) as usize;
                if self.apply_preset_slot(idx) {
                    self.sync_sliders(h);
                    true
                } else {
                    false
                }
            }
            id if (BG_BASE..BG_BASE + 10).contains(&id) => {
                self.background = (id - BG_BASE) as usize;
                self.enabled = true;
                true
            }
            id if (RATIO_BASE..RATIO_BASE + 5).contains(&id) => {
                self.ratio = RATIOS[(id - RATIO_BASE) as usize].0;
                self.enabled = true;
                true
            }
            id if (HEADER_BASE..HEADER_BASE + 3).contains(&id) => {
                self.header = match id - HEADER_BASE {
                    0 => Header::None,
                    1 => Header::Mac,
                    _ => Header::Windows,
                };
                self.enabled = true;
                true
            }
            FIRST_COLOR | LAST_COLOR => self.choose_color(h, id),
            _ => false,
        }
    }
}
