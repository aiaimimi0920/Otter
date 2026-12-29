//! DPI-scaled composer slots, preset selector, stepper and dual-index references.
use crate::{
    ai_flow_contract::PresetFlow, desktop::pin_ai_spatial::target::dip_px, ui_text::text as tr,
};
use windows::Win32::Foundation::{POINT, RECT};

pub(in crate::desktop) const COMPOSER_W_DIP: i32 = 344;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum ComposerHit {
    PlusMenu,
    FlowMenu,
    LayerMinus,
    LayerPlus,
    Submit,
    ChipInsert(usize),
    ChipRemove(usize),
}

pub(in crate::desktop) struct ChipRect {
    pub index: usize,
    pub chip: RECT,
    pub insert: RECT,
    pub remove: RECT,
}

pub(in crate::desktop) struct ComposerLayout {
    pub width: i32,
    pub height: i32,
    pub chips: Vec<ChipRect>,
    pub edit_rect: RECT,
    pub plus_btn: RECT,
    pub flow_btn: RECT,
    pub stepper_box: Option<(RECT, RECT, RECT)>, // (full_pill, minus_btn, plus_btn)
    pub submit_btn: RECT,
}

pub(in crate::desktop) fn preset_label(preset: PresetFlow) -> &'static str {
    match preset {
        PresetFlow::None => tr("pin-ai-flow-none"),
        PresetFlow::SplitLayers { .. } => tr("pin-ai-flow-split"),
        PresetFlow::ExtractAndFill => tr("pin-ai-flow-fill"),
        PresetFlow::ExtractSubject => tr("pin-ai-flow-extract"),
        PresetFlow::MaskRedraw => tr("pin-ai-flow-mask"),
    }
}

impl ComposerHit {
    pub(super) fn tooltip(self, preset: PresetFlow, batch: bool) -> &'static str {
        tr(match self {
            Self::PlusMenu => "pin-ai-add-reference",
            Self::FlowMenu => return preset_label(preset),
            Self::LayerMinus => "pin-ai-layer-minus",
            Self::LayerPlus => "pin-ai-layer-plus",
            Self::Submit if batch => "pin-ai-queue",
            Self::Submit => "pin-ai-send",
            Self::ChipInsert(_) => "pin-ai-reference-insert",
            Self::ChipRemove(_) => "pin-ai-reference-remove",
        })
    }

    pub(super) fn enabled(self, preset: PresetFlow, has_text: bool) -> bool {
        match self {
            Self::Submit => has_text || preset != PresetFlow::None,
            Self::LayerMinus => matches!(preset, PresetFlow::SplitLayers {count} if count > 2),
            Self::LayerPlus => matches!(preset, PresetFlow::SplitLayers {count} if count < 6),
            _ => true,
        }
    }
}

pub(in crate::desktop) fn compute_composer_layout(
    ref_labels: &[(String, String)], // (uid, short_label)
    preset: PresetFlow,
    dpi: u32,
) -> ComposerLayout {
    let w = dip_px(COMPOSER_W_DIP, dpi);
    let pad_x = dip_px(12, dpi);
    let pad_top = dip_px(9, dpi);
    let chip_h = dip_px(20, dpi);
    let chip_gap = dip_px(5, dpi);

    let mut chips = Vec::with_capacity(ref_labels.len());
    let mut cur_y = pad_top;
    if !ref_labels.is_empty() {
        let mut cur_x = pad_x;
        let max_x = w - pad_x;
        for (index, (uid, label)) in ref_labels.iter().enumerate() {
            let char_est = uid.chars().count() + label.chars().count().min(8);
            let cw = dip_px((34 + char_est as i32 * 6).clamp(68, 146), dpi);
            if cur_x + cw > max_x && cur_x > pad_x {
                cur_x = pad_x;
                cur_y += chip_h + dip_px(4, dpi);
            }
            let chip = RECT {
                left: cur_x,
                top: cur_y,
                right: (cur_x + cw).min(max_x),
                bottom: cur_y + chip_h,
            };
            let rm_w = dip_px(16, dpi);
            let remove = RECT {
                left: (chip.right - rm_w).max(chip.left),
                top: chip.top,
                right: chip.right,
                bottom: chip.bottom,
            };
            let insert = RECT {
                left: chip.left,
                top: chip.top,
                right: remove.left,
                bottom: chip.bottom,
            };
            chips.push(ChipRect {
                index,
                chip,
                insert,
                remove,
            });
            cur_x = chip.right + chip_gap;
        }
        cur_y += chip_h + dip_px(6, dpi);
    }

    let edit_h = dip_px(40, dpi);
    let edit_rect = RECT {
        left: pad_x,
        top: cur_y,
        right: (w - pad_x).max(pad_x + 40),
        bottom: cur_y + edit_h,
    };

    let bar_top = edit_rect.bottom + dip_px(6, dpi);
    let bar_h = dip_px(28, dpi);
    let bar_bottom = bar_top + bar_h;

    let plus_btn = RECT {
        left: pad_x,
        top: bar_top,
        right: pad_x + bar_h,
        bottom: bar_bottom,
    };

    let flow_w = bar_h;
    let flow_btn = RECT {
        left: plus_btn.right + dip_px(2, dpi),
        top: bar_top,
        right: plus_btn.right + dip_px(2, dpi) + flow_w,
        bottom: bar_bottom,
    };

    let stepper_box = if matches!(preset, PresetFlow::SplitLayers { .. }) {
        let sx = flow_btn.right + dip_px(5, dpi);
        let sw = dip_px(92, dpi);
        let pill = RECT {
            left: sx,
            top: bar_top,
            right: sx + sw,
            bottom: bar_bottom,
        };
        let btn_w = dip_px(22, dpi);
        let minus = RECT {
            left: pill.left,
            top: bar_top,
            right: pill.left + btn_w,
            bottom: bar_bottom,
        };
        let plus = RECT {
            left: pill.right - btn_w,
            top: bar_top,
            right: pill.right,
            bottom: bar_bottom,
        };
        Some((pill, minus, plus))
    } else {
        None
    };

    let submit_btn = RECT {
        left: w - pad_x - bar_h,
        top: bar_top,
        right: w - pad_x,
        bottom: bar_bottom,
    };

    let height = bar_bottom + dip_px(9, dpi);
    ComposerLayout {
        width: w,
        height,
        chips,
        edit_rect,
        plus_btn,
        flow_btn,
        stepper_box,
        submit_btn,
    }
}

pub(in crate::desktop) fn hit_test_composer(
    layout: &ComposerLayout,
    pt: POINT,
) -> Option<ComposerHit> {
    let contains = |r: RECT| pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
    if contains(layout.plus_btn) {
        return Some(ComposerHit::PlusMenu);
    }
    if contains(layout.flow_btn) {
        return Some(ComposerHit::FlowMenu);
    }
    if let Some((_, minus, plus)) = layout.stepper_box {
        if contains(minus) {
            return Some(ComposerHit::LayerMinus);
        }
        if contains(plus) {
            return Some(ComposerHit::LayerPlus);
        }
    }
    if contains(layout.submit_btn) {
        return Some(ComposerHit::Submit);
    }
    for c in &layout.chips {
        if contains(c.remove) {
            return Some(ComposerHit::ChipRemove(c.index));
        }
        if contains(c.insert) {
            return Some(ComposerHit::ChipInsert(c.index));
        }
    }
    None
}
