//! Deterministic DPI-scaled layout and hit-testing for the Alt+E Bottom-Attached AI Panel.
//! Top row uses 5 pure-icon Scheme B toggles (`自动 AI 提示`, `AI 编辑框在钉图上显示`, `流程润色`,
//! `批次发送`, `额外展开`) + an optional fixed-position primary action.
use super::{
    model::{send_all_caption, AiTask, TaskStatus},
    target::dip_px,
};
use crate::ui_text::text as tr;
use windows::Win32::Foundation::{POINT, RECT};

pub(in crate::desktop) const PANEL_MIN_W_DIP: i32 = 340;
pub(in crate::desktop) const MAX_VISIBLE_TASKS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum ToggleKind {
    AutoHint,
    EditorOnPin,
    FlowPolish,
    BatchMode,
    ExtraExpand,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum PrimarySlot {
    Hidden,
    SendAll { queued: usize },
    ApplyAll,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum HitPart {
    Toggle(ToggleKind),
    Primary,
    TaskLocate(u64),
    TaskPrompt(u64),
    TaskCommitEdit(u64),
    TaskApprove(u64, bool),
    TaskDelete(u64),
}

pub(in crate::desktop) struct RowRects {
    pub task_id: u64,
    pub row: RECT,
    pub locate: RECT,
    pub prompt: RECT,
    pub commit_circle: Option<RECT>,
    pub status_area: RECT,
    pub approve_yes: Option<RECT>,
    pub approve_no: Option<RECT>,
    pub delete: RECT,
}

pub(in crate::desktop) struct PanelLayout {
    pub width: i32,
    pub height: i32,
    pub divider_y: Option<i32>,
    pub top_divider_x: Option<i32>,
    pub toggles: [(ToggleKind, RECT); 5],
    pub primary: Option<RECT>,
    pub rows: Vec<RowRects>,
    pub max_scroll: usize,
}

pub(in crate::desktop) fn tooltip_for_hit(part: HitPart, slot: PrimarySlot) -> Option<String> {
    match part {
        HitPart::Toggle(ToggleKind::AutoHint) => Some(tr("pin-ai-auto-hint").to_owned()),
        HitPart::Toggle(ToggleKind::EditorOnPin) => Some(tr("pin-ai-on-pin-editor").to_owned()),
        HitPart::Toggle(ToggleKind::FlowPolish) => Some(tr("pin-ai-flow-polish").to_owned()),
        HitPart::Toggle(ToggleKind::BatchMode) => Some(tr("pin-ai-batch-mode").to_owned()),
        HitPart::Toggle(ToggleKind::ExtraExpand) => Some(tr("pin-ai-extra-expand").to_owned()),
        HitPart::Primary => match slot {
            PrimarySlot::ApplyAll => Some(tr("pin-ai-apply-all").to_owned()),
            PrimarySlot::SendAll { queued } => Some(send_all_caption(queued)),
            PrimarySlot::Hidden => None,
        },
        _ => None,
    }
}

pub(in crate::desktop) fn primary_slot(
    batch_mode: bool,
    extra_expand: bool,
    in_place_review: bool,
    tasks: &[AiTask],
) -> PrimarySlot {
    let has_review = !extra_expand && in_place_review && tasks.iter().any(AiTask::is_review);
    if has_review {
        PrimarySlot::ApplyAll
    } else if batch_mode {
        let queued = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Queued)
            .count();
        PrimarySlot::SendAll { queued }
    } else {
        PrimarySlot::Hidden
    }
}

pub(in crate::desktop) fn compute_panel_size(
    pin_outer_w: i32,
    work_w: i32,
    task_count: usize,
    slot: PrimarySlot,
    dpi: u32,
) -> (i32, i32) {
    if task_count == 0 {
        let desired = if slot == PrimarySlot::Hidden {
            152
        } else {
            188
        };
        return (
            dip_px(desired, dpi).min(work_w.max(dip_px(40, dpi))),
            dip_px(38, dpi),
        );
    }
    let width = pin_outer_w
        .max(dip_px(PANEL_MIN_W_DIP, dpi))
        .min(work_w.max(dip_px(260, dpi)));
    let rows = task_count.min(MAX_VISIBLE_TASKS) as i32;
    let list_h = rows * dip_px(28, dpi) + (rows - 1) * dip_px(4, dpi);
    (width, dip_px(44, dpi) + list_h + dip_px(6, dpi))
}

pub(in crate::desktop) fn place_below_pin(
    pin_outer: RECT,
    work: RECT,
    (width, height): (i32, i32),
    ctrl_e_stack: Option<RECT>,
    dpi: u32,
) -> RECT {
    let left =
        (pin_outer.left - dip_px(12, dpi)).clamp(work.left, (work.right - width).max(work.left));
    let below = match ctrl_e_stack {
        Some(ce) if ce.top >= pin_outer.bottom => ce.bottom,
        _ => pin_outer.bottom,
    };
    let above = match ctrl_e_stack {
        Some(ce) if ce.bottom <= pin_outer.top => ce.top - height,
        _ => pin_outer.top - height,
    };
    let top = if below + height <= work.bottom {
        below
    } else if above >= work.top {
        above
    } else if pin_outer.bottom + height <= work.bottom {
        pin_outer.bottom
    } else {
        (work.bottom - height).max(work.top)
    };
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

pub(in crate::desktop) fn compute_layout(
    client_w: i32,
    tasks: &[AiTask],
    editing_id: Option<u64>,
    extra_expand: bool,
    in_place_review: bool,
    slot: PrimarySlot,
    scroll_index: usize,
    dpi: u32,
) -> PanelLayout {
    // Round absolute DIP edges, not a running sum of rounded gaps.
    let face = |left| RECT {
        left: dip_px(left, dpi),
        top: dip_px(7, dpi),
        right: dip_px(left + 24, dpi),
        bottom: dip_px(31, dpi),
    };

    let kinds = [
        ToggleKind::AutoHint,
        ToggleKind::EditorOnPin,
        ToggleKind::FlowPolish,
        ToggleKind::BatchMode,
        ToggleKind::ExtraExpand,
    ];
    let toggles = std::array::from_fn(|i| (kinds[i], face(8 + i as i32 * 28)));
    let primary = (slot != PrimarySlot::Hidden).then(|| face(156));
    let top_divider_x = primary.map(|_| dip_px(150, dpi));
    let divider_y = dip_px(38, dpi);

    if tasks.is_empty() {
        return PanelLayout {
            width: client_w,
            height: divider_y,
            divider_y: None,
            top_divider_x,
            toggles,
            primary,
            rows: Vec::new(),
            max_scroll: 0,
        };
    }

    let pad = dip_px(6, dpi);
    let gap = dip_px(5, dpi);
    let list_top = dip_px(44, dpi);
    let item_h = dip_px(28, dpi);
    let item_gap = dip_px(4, dpi);

    let max_scroll = tasks.len().saturating_sub(MAX_VISIBLE_TASKS);
    let start = scroll_index.min(max_scroll);
    let slice = &tasks[start..(start + MAX_VISIBLE_TASKS).min(tasks.len())];
    let mut rows = Vec::with_capacity(slice.len());
    let mut y = list_top;

    for task in slice {
        let row = RECT {
            left: pad,
            top: y,
            right: (client_w - pad).max(pad + 1),
            bottom: y + item_h,
        };
        let inner_pad = dip_px(5, dpi);
        let locate_w = dip_px(94, dpi);
        let locate = RECT {
            left: row.left + inner_pad,
            top: row.top + dip_px(4, dpi),
            right: row.left + inner_pad + locate_w,
            bottom: row.bottom - dip_px(4, dpi),
        };
        let del_w = dip_px(20, dpi);
        let delete = RECT {
            left: row.right - inner_pad - del_w,
            top: row.top + dip_px(4, dpi),
            right: row.right - inner_pad,
            bottom: row.bottom - dip_px(4, dpi),
        };

        let is_editing = editing_id == Some(task.id) || task.status == TaskStatus::Editing;
        let is_review_row = !extra_expand && in_place_review && task.is_review();

        let (commit_circle, status_area, approve_yes, approve_no, prompt_right) = if is_editing {
            let cs = dip_px(20, dpi);
            let cy_top = row.top + (item_h - cs) / 2;
            let circle = RECT {
                left: delete.left - gap - cs,
                top: cy_top,
                right: delete.left - gap,
                bottom: cy_top + cs,
            };
            (Some(circle), RECT::default(), None, None, circle.left - gap)
        } else if is_review_row {
            let grp_w = dip_px(92, dpi);
            let grp = RECT {
                left: delete.left - gap - grp_w,
                top: row.top + dip_px(3, dpi),
                right: delete.left - gap,
                bottom: row.bottom - dip_px(3, dpi),
            };
            let mid = (grp.left + grp.right) / 2;
            let yes = RECT {
                left: grp.left + 1,
                top: grp.top + 1,
                right: mid,
                bottom: grp.bottom - 1,
            };
            let no = RECT {
                left: mid,
                top: grp.top + 1,
                right: grp.right - 1,
                bottom: grp.bottom - 1,
            };
            (None, grp, Some(yes), Some(no), grp.left - dip_px(6, dpi))
        } else {
            let st_w = dip_px(76, dpi);
            let st = RECT {
                left: delete.left - gap - st_w,
                top: row.top + dip_px(4, dpi),
                right: delete.left - gap,
                bottom: row.bottom - dip_px(4, dpi),
            };
            (None, st, None, None, st.left - dip_px(6, dpi))
        };

        let prompt = RECT {
            left: locate.right + dip_px(6, dpi),
            top: row.top + dip_px(4, dpi),
            right: prompt_right.max(locate.right + dip_px(16, dpi)),
            bottom: row.bottom - dip_px(4, dpi),
        };

        rows.push(RowRects {
            task_id: task.id,
            row,
            locate,
            prompt,
            commit_circle,
            status_area,
            approve_yes,
            approve_no,
            delete,
        });
        y += item_h + item_gap;
    }

    let bottom = rows.last().map_or(list_top + item_h, |r| r.row.bottom) + pad;
    PanelLayout {
        width: client_w,
        height: bottom,
        divider_y: Some(divider_y),
        top_divider_x,
        toggles,
        primary,
        rows,
        max_scroll,
    }
}

pub(in crate::desktop) fn hit_test(layout: &PanelLayout, pt: POINT) -> Option<HitPart> {
    let contains = |r: RECT| pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
    for &(kind, rc) in &layout.toggles {
        if contains(rc) {
            return Some(HitPart::Toggle(kind));
        }
    }
    if let Some(rc) = layout.primary {
        if contains(rc) {
            return Some(HitPart::Primary);
        }
    }
    for row in &layout.rows {
        if !contains(row.row) {
            continue;
        }
        if contains(row.delete) {
            return Some(HitPart::TaskDelete(row.task_id));
        }
        if let Some(c) = row.commit_circle {
            if contains(c) {
                return Some(HitPart::TaskCommitEdit(row.task_id));
            }
        }
        if let Some(yes) = row.approve_yes {
            if contains(yes) {
                return Some(HitPart::TaskApprove(row.task_id, true));
            }
        }
        if let Some(no) = row.approve_no {
            if contains(no) {
                return Some(HitPart::TaskApprove(row.task_id, false));
            }
        }
        if contains(row.locate) {
            return Some(HitPart::TaskLocate(row.task_id));
        }
        if contains(row.prompt) {
            return Some(HitPart::TaskPrompt(row.task_id));
        }
    }
    None
}
