//! Range sliders, dynamic visibility, and click/drag event dispatch for Collapsible Beautify Frame.
use super::*;
use crate::app_settings_document::{MAX_BEAUTIFY_PRESETS, MAX_PADDING, MAX_RADIUS, MAX_STRENGTH};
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

/// Body coordinates are relative to the card header so scrolling only changes the origin.
fn layout_body(
    preset_count: usize,
    on: bool,
    custom_bg: bool,
    mut place: impl FnMut(i32, [i32; 4], bool),
) {
    // Keep the four built-ins full width. Extra slots share the background caption's
    // space, leaving both custom colors accessible without growing the scroll range.
    let count = preset_count.min(MAX_BEAUTIFY_PRESETS) as i32;
    for (start, end, width, y) in [(0, count.min(4), 186, 4), (4, count, 96, 21)] {
        for index in start..end {
            let stride = (width + 2) / (end - start);
            let x = 17 + (index - start) * stride;
            place(PRESET_BASE + index, [x, y, stride - 2, 14], on);
        }
    }
    for index in count..MAX_BEAUTIFY_PRESETS as i32 {
        place(PRESET_BASE + index, [0; 4], false);
    }
    place(BACKGROUND_LABEL, [16, 23, 96, 11], on && count <= 4);
    place(FIRST_COLOR, [120, 21, 16, 14], on && custom_bg);
    place(LAST_COLOR, [139, 21, 16, 14], on && custom_bg);
    place(BG_BASE + 9, [160, 21, 44, 14], on);
    for i in 0..9 {
        place(BG_BASE + i, [16 + i * 21, 37, 19, 15], on);
    }

    place(RATIO_LABEL, [0; 4], false);
    let ratios = [(17, 38), (57, 35), (94, 35), (131, 35), (168, 35)];
    for (i, (x, w)) in ratios.into_iter().enumerate() {
        place(RATIO_BASE + i as i32, [x, 55, w, 14], on);
    }
    for (x, caption, slider) in [
        (16, PADDING_LABEL, PADDING),
        (81, RADIUS_LABEL, RADIUS),
        (146, SHADOW_LABEL, SHADOW_SLIDER),
    ] {
        place(caption, [x, 72, 58, 10], on);
        place(slider, [x, 82, 58, 11], on);
    }

    let y = BODY_H - 19;
    place(HEADER_BASE, [17, y, 35, 14], on);
    place(HEADER_BASE + 1, [54, y, 35, 14], on);
    place(HEADER_BASE + 2, [91, y, 43, 14], on);
    place(AUTO_BALANCE, [140, y, 64, 14], on);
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
        for (i, slot) in self
            .presets
            .slots
            .iter()
            .take(MAX_BEAUTIFY_PRESETS)
            .enumerate()
        {
            label(h, PRESET_BASE + i as i32, &slot.display_label())?;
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
        use super::super::layout::{place_dlu, ACTION_H, BEAUTIFY_HEADER_H};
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
        layout_body(
            self.presets.slots.len(),
            on,
            custom_bg,
            |id, [x, y, w, height], visible| {
                place_dlu(h, id, x, body_y + y, w, height, visible);
            },
        );
        if let Some(sl) = &self.sliders {
            sl.padding.set_visible(on);
            sl.radius.set_visible(on);
            sl.shadow.set_visible(on);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn compact_body_keeps_presets_first_and_balance_beside_headers() {
        let mut visible = BTreeMap::new();
        for count in 1..=MAX_BEAUTIFY_PRESETS {
            for custom in [true, false] {
                let case = format!("{count} presets, custom={custom}");
                // Reuse the previous set to catch stale controls after a layout change.
                layout_body(count, true, custom, |id, rect, show| {
                    if show {
                        visible.insert(id, rect);
                    } else {
                        visible.remove(&id);
                    }
                });
                for i in 0..MAX_BEAUTIFY_PRESETS {
                    let button = visible.get(&(PRESET_BASE + i as i32));
                    assert_eq!(button.is_some(), i < count, "{case}: slot {i}");
                    if let Some(&[_, y, w, _]) = button {
                        assert!(w >= 45, "{case}: compressed slot {i}");
                        assert_eq!(y, if i < 4 { 4 } else { 21 }, "{case}: slot {i}");
                    }
                }
                for id in [FIRST_COLOR, LAST_COLOR] {
                    assert_eq!(visible.contains_key(&id), custom, "{case}: color {id}");
                }
                assert_eq!(
                    visible.contains_key(&BACKGROUND_LABEL),
                    count <= 4,
                    "{case}"
                );
                for id in (BG_BASE..BG_BASE + 10)
                    .chain(RATIO_BASE..RATIO_BASE + 5)
                    .chain([
                        PADDING,
                        RADIUS,
                        SHADOW_SLIDER,
                        PADDING_LABEL,
                        RADIUS_LABEL,
                        SHADOW_LABEL,
                    ])
                {
                    assert!(visible.contains_key(&id), "{case}: missing {id}");
                }
                let [balance_x, y, width, height] = visible[&AUTO_BALANCE];
                assert!(width >= 64, "{case}: switch and caption");
                for id in HEADER_BASE..HEADER_BASE + 3 {
                    let [x, top, w, h] = visible[&id];
                    assert_eq!((top, h), (y, height), "{case}: header {id}");
                    assert!(x + w < balance_x, "{case}: header {id}");
                }
                for (&id, &[x, y, w, h]) in &visible {
                    assert!(x >= 16 && x + w <= 204 && w > 0, "{case}: width {id}");
                    assert!(
                        y >= 4 && y + h <= BODY_H - 4 && h > 0,
                        "{case}: height {id}"
                    );
                    for (&other, &[left, top, width, height]) in visible.range(..id) {
                        assert!(
                            x + w <= left || left + width <= x || y + h <= top || top + height <= y,
                            "{case}: {id} overlaps {other}"
                        );
                    }
                }
            }
            layout_body(count, false, true, |id, _, show| {
                assert!(!show, "{count} presets: {id} still visible after collapse");
                visible.remove(&id);
            });
            assert!(
                visible.is_empty(),
                "{count} presets: stale controls {visible:?}"
            );
        }
    }
}
