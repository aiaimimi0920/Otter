//! Deterministic DPI-scaled layout and hit-testing for the Alt+E Bottom-Attached AI Panel.
//! Top row uses 5 pure-icon Scheme B toggles (`自动 AI 提示`, `AI 编辑框在贴图上显示`, `流程润色`,
//! `批次发送`, `额外展开`) + an optional fixed-position primary action.
use super::{
    model::{send_all_caption, AiTask, TaskStatus},
    target::dip_px,
};
use crate::ui_text::text as tr;
use neuro_mini_ui::{strip_icons, Button, Frame, Item, Layout};
use std::{cell::RefCell, rc::Rc};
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

impl PrimarySlot {
    pub(super) fn enabled(self) -> bool {
        !matches!(self, Self::Hidden | Self::SendAll { queued: 0 })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum HitPart {
    Toggle(ToggleKind),
    Primary,
    TaskLocate(u64),
    TaskPrompt(u64),
    TaskCommitEdit(u64),
    TaskApprove(u64, bool),
    TaskRetry(u64),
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
    pub retry: Option<RECT>,
    pub reedit: Option<RECT>,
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
        HitPart::TaskRetry(_) => Some(tr("pin-ai-task-retry").to_owned()),
        HitPart::TaskPrompt(_) => Some(tr("pin-ai-task-reedit").to_owned()),
        HitPart::TaskDelete(_) => Some(tr("pin-ai-task-remove").to_owned()),
        HitPart::TaskLocate(_) => Some(tr("pin-ai-task-locate").to_owned()),
        HitPart::TaskCommitEdit(_) => Some(tr("pin-ai-send").to_owned()),
        HitPart::TaskApprove(_, yes) => Some(
            tr(if yes {
                "pin-ai-approve-yes"
            } else {
                "pin-ai-approve-no"
            })
            .to_owned(),
        ),
    }
}

// Ctrl+E's layout owns the DPI rounding, 28 DIP hit slots, 6 DIP margins and
// divider. The host owns the task rows and EDIT, so it cannot hand GWLP_USERDATA
// to a second toolbar. Only item kinds (not captions/icons) affect this layout.
fn strip_layout(slot: PrimarySlot, dpi: u32) -> Rc<Layout> {
    const BUTTON: Item = Item::Button(Button {
        id: 1,
        label: "",
        icon: strip_icons::APPLY,
        dropdown: false,
    });
    const ITEMS: [Item; 7] = [
        BUTTON,
        BUTTON,
        BUTTON,
        BUTTON,
        BUTTON,
        Item::Divider,
        BUTTON,
    ];
    // Follow and pointer tracking can request this geometry every frame. Cache
    // only the last two toolbar variants, not the task list or any window data.
    thread_local! {
        static STRIPS: RefCell<Option<(u32, [Rc<Layout>; 2])>> = const { RefCell::new(None) };
    }
    STRIPS.with_borrow_mut(|cache| {
        if cache.as_ref().is_none_or(|(scale, _)| *scale != dpi) {
            *cache = Some((
                dpi,
                [5, 7].map(|n| Rc::new(Layout::new(&ITEMS[..n], dpi, i32::MAX))),
            ));
        }
        cache.as_ref().unwrap().1[usize::from(slot != PrimarySlot::Hidden)].clone()
    })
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
        let strip = strip_layout(slot, dpi);
        return (strip.width.min(work_w.max(dip_px(40, dpi))), strip.height);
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
    let strip = strip_layout(slot, dpi);
    let face = |f: &Frame| RECT {
        left: f.x,
        top: f.y,
        right: f.x + f.width,
        bottom: f.y + f.height,
    };

    let kinds = [
        ToggleKind::AutoHint,
        ToggleKind::EditorOnPin,
        ToggleKind::FlowPolish,
        ToggleKind::BatchMode,
        ToggleKind::ExtraExpand,
    ];
    let toggles = std::array::from_fn(|i| (kinds[i], face(&strip.slots[i])));
    let primary = strip.slots.get(5).map(face);
    let top_divider_x = strip.dividers.first().map(|f| f.x + f.width / 2);
    let divider_y = strip.height;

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
        let locate_w = dip_px(94, dpi).min((client_w - 2 * pad) / 4);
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
        let failed = !is_editing && matches!(task.status, TaskStatus::Failed);
        let action = |n: i32| RECT {
            left: delete.left - n * (del_w + gap),
            right: delete.right - n * (del_w + gap),
            ..delete
        };
        let reedit = failed.then(|| action(1));
        let retry = failed.then(|| action(2));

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
            let grp_w = dip_px(104, dpi).min((client_w - 2 * pad) * 2 / 5);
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
            let st_w = dip_px(if failed { 48 } else { 84 }, dpi);
            let right = retry.unwrap_or(delete).left - gap;
            let st = RECT {
                left: right - st_w,
                top: row.top + dip_px(4, dpi),
                right,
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
            retry,
            reedit,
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
        if row.retry.is_some_and(contains) {
            return Some(HitPart::TaskRetry(row.task_id));
        }
        if row.reedit.is_some_and(contains) {
            return Some(HitPart::TaskPrompt(row.task_id));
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
        if row.reedit.is_none() && contains(row.prompt) {
            return Some(HitPart::TaskPrompt(row.task_id));
        }
    }
    None
}
