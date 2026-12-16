//! Position left child strips and the image/border together; pure dragging reads existing layout without fields, control relayout, or waiting for host notifications.
use super::*;
fn target(anchor: RECT, work: RECT, size: (i32, i32)) -> Result<RECT> {
    if size.0 > work.right - work.left || size.1 > work.bottom - work.top {
        return Err(Error::new(
            E_BOUNDS,
            "Work area cannot contain pin settings",
        ));
    }
    Ok(super::super::pin_settings_geometry::place(
        anchor, work, size,
    ))
}
pub(super) unsafe fn place(owner: HWND, state: &State, panel: &PropertyPanel) -> Result<()> {
    let mut anchor = RECT::default();
    GetWindowRect(owner, &mut anchor)?;
    let work = super::super::tool_panel::position::work_area(&anchor)?;
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(owner).max(96);
    let outer = crate::desktop::pin_border_style::outer_rect(owner, state, anchor, dpi);
    panel.set_max_height(work.bottom - work.top)?;
    let size = panel.size();
    let next = target(outer, work, size)?;
    if let Some(hwnd) = panel.window().filter(|h| IsWindowVisible(*h).as_bool()) {
        let mut old = RECT::default();
        if GetWindowRect(hwnd, &mut old).is_ok()
            && old.right - old.left == size.0
            && old.bottom - old.top == size.1
        {
            if old != next {
                SetWindowPos(
                    hwnd,
                    None,
                    next.left,
                    next.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )?;
            }
            return Ok(());
        }
    }
    panel.place(next)
}
fn panel(state: &State) -> Option<Rc<PropertyPanel>> {
    let session = state.pin_settings.try_borrow().ok()?;
    session.open.then(|| session.panel.clone()).flatten()
}
pub(in crate::desktop) unsafe fn moving_position(
    owner: HWND,
    state: &State,
    proposed: RECT,
    work: RECT,
) -> Result<Option<(HWND, RECT)>> {
    let Some(panel) = panel(state) else {
        return Ok(None);
    };
    let Some(hwnd) = panel.window().filter(|h| IsWindowVisible(*h).as_bool()) else {
        return Ok(None);
    };
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(owner).max(96);
    let outer = crate::desktop::pin_border_style::outer_rect(owner, state, proposed, dpi);
    Ok(Some((hwnd, target(outer, work, panel.size())?)))
}
pub(in crate::desktop) unsafe fn follow(owner: HWND, state: &State) {
    // EndDeferWindowPos can notify the host while all its popups are being hidden.
    if !IsWindowVisible(owner).as_bool() {
        return;
    }
    if let Some(panel) = panel(state) {
        if let Err(error) = place(owner, state, &panel) {
            eprintln!("native-pin-settings-follow: {error}");
        }
    }
}
