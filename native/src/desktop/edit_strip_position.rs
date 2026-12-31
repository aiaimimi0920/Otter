//! Otter owns pin attachment policy; themes project attached rows only, and pure movement neither relayouts tools nor accesses application models.
use super::super::position::work_area;
use super::*;
fn px(dip: i32, dpi: u32) -> i32 {
    ((i64::from(dip) * i64::from(dpi.max(96)) + 48) / 96) as i32
}
fn stack_bounds(main: RECT, attached: Option<RECT>) -> RECT {
    let Some(bar) = attached else { return main };
    RECT {
        left: main.left.min(bar.left),
        top: main.top.min(bar.top),
        right: main.right.max(bar.right),
        bottom: main.bottom.max(bar.bottom),
    }
}
pub(in crate::desktop) unsafe fn visible_stack(state: &State) -> Result<Option<RECT>> {
    let panel = state.tool_panel.get();
    if !neuro_mini_ui::is_toolbar(panel) || !IsWindowVisible(panel).as_bool() {
        return Ok(None);
    }
    let mut main = RECT::default();
    GetWindowRect(panel, &mut main)?;
    let attached = if let Some((bar, mut rect)) = neuro_mini_ui::attached_position(panel, main)? {
        GetWindowRect(bar, &mut rect)?;
        Some(rect)
    } else {
        None
    };
    Ok(Some(stack_bounds(main, attached)))
}
unsafe fn secondary_height(panel: HWND, work: RECT) -> Result<i32> {
    Ok(neuro_mini_ui::attached_position(panel, work)?
        .map_or(0, |(_, rect)| (rect.bottom - rect.top).max(0)))
}
pub(in crate::desktop::tool_panel) unsafe fn place(
    owner: HWND,
    state: &State,
    proposed: Option<RECT>,
) -> Result<()> {
    let panel = state.tool_panel.get();
    let mut anchor = proposed.unwrap_or_default();
    if proposed.is_none() {
        GetWindowRect(owner, &mut anchor)?;
    }
    let work = work_area(&anchor)?;
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(owner).max(96);
    neuro_mini_ui::resize(panel, work.right - work.left, dpi)?;
    let mut old = RECT::default();
    GetWindowRect(panel, &mut old)?;
    let outer = crate::desktop::pin_border_style::outer_rect(owner, state, anchor, dpi);
    let secondary = secondary_height(panel, work)?;
    let target = anchored_stack(
        outer,
        work,
        old.right - old.left,
        old.bottom - old.top,
        secondary,
        px(4, dpi),
        px(12, dpi),
    );
    if old != target {
        SetWindowPos(
            panel,
            None,
            target.left,
            target.top,
            target.right - target.left,
            target.bottom - target.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )?;
    }
    neuro_mini_ui::sync_attached(panel)
}
pub(in crate::desktop) unsafe fn moving_positions(
    owner: HWND,
    state: &State,
    proposed: RECT,
) -> Result<Vec<(HWND, RECT)>> {
    let work = work_area(&proposed)?;
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(owner).max(96);
    let panel = state.tool_panel.get();
    let mut result = Vec::new();
    // During a drag the HWNDs still report the previous frame. Stack against the proposed pair.
    let ctrl_e_stack = if neuro_mini_ui::is_toolbar(panel) && IsWindowVisible(panel).as_bool() {
        let mut rect = RECT::default();
        GetWindowRect(panel, &mut rect)?;
        let outer = crate::desktop::pin_border_style::outer_rect(owner, state, proposed, dpi);
        let next = anchored_stack(
            outer,
            work,
            rect.right - rect.left,
            rect.bottom - rect.top,
            secondary_height(panel, work)?,
            px(4, dpi),
            px(12, dpi),
        );
        let attached = neuro_mini_ui::attached_position(panel, next)?;
        result.push((panel, next));
        result.extend(attached);
        Some(stack_bounds(next, attached.map(|(_, rect)| rect)))
    } else {
        None
    };
    result.extend(crate::desktop::pin_settings::moving_position(
        owner, state, proposed, work,
    )?);
    result.extend(crate::desktop::pin_ai_spatial::moving_positions(
        owner,
        state,
        proposed,
        work,
        ctrl_e_stack,
    ));
    Ok(result)
}

pub(in crate::desktop) fn toolbar_bounds(
    rect: RECT,
) -> otter_interaction::toolbar_placement::Bounds {
    otter_interaction::toolbar_placement::Bounds {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

pub(in crate::desktop) fn anchored_stack(
    anchor: RECT,
    work: RECT,
    width: i32,
    height: i32,
    secondary: i32,
    margin: i32,
    overhang: i32,
) -> RECT {
    let target = otter_interaction::toolbar_placement::anchored_stack(
        toolbar_bounds(anchor),
        toolbar_bounds(work),
        width,
        height,
        secondary,
        margin,
        overhang,
    );
    RECT {
        left: target.left,
        top: target.top,
        right: target.right,
        bottom: target.bottom,
    }
}
