//! Reserve a square after the native percent editor without replacing its input, steps or draft.
use super::{LOCK_CTRL_ID, OPACITY};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BitBlt, InvalidateRect, MapWindowPoints, HDC, SRCCOPY};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetDlgItem, GetParent, GetWindowLongW, GetWindowRect, SetWindowPos, GWL_STYLE,
    SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    WINDOWPOS, WM_NCDESTROY, WM_WINDOWPOSCHANGING, WS_VISIBLE,
};

const STEP_SUBCLASS: usize = 0x4f54_5053;
struct Row {
    width: i32,
    height: i32,
    side: i32,
    gap: i32,
    step: i32,
    suffix: i32,
    edit_left: i32,
}

impl Row {
    unsafe fn get(viewport: HWND) -> Option<Self> {
        let mut rc = RECT::default();
        GetClientRect(viewport, &mut rc).ok()?;
        let dpi = GetDpiForWindow(viewport).max(96) as i32;
        let px = |dip| (dip * dpi + 48) / 96;
        // Match the toolkit's stacked Number row: 22 DIP leading icon, 12 DIP unit, 14 DIP steps.
        let row = Self {
            width: rc.right,
            height: rc.bottom,
            side: px(28),
            gap: px(4),
            step: px(14),
            suffix: px(12),
            edit_left: px(22),
        };
        (row.edit_width() > 0).then_some(row)
    }
    fn lock_left(&self) -> i32 {
        self.width - self.side
    }
    fn number_right(&self) -> i32 {
        self.lock_left() - self.gap
    }
    fn step_left(&self) -> i32 {
        // The native steps paint a fragment of the full-width face. Leave its rounded cap exposed.
        self.number_right() - self.gap - self.step
    }
    fn edit_width(&self) -> i32 {
        self.step_left() - self.suffix - self.edit_left
    }
}

unsafe fn origin(child: HWND, viewport: HWND) -> POINT {
    let mut point = POINT::default();
    MapWindowPoints(
        Some(child),
        Some(viewport),
        std::slice::from_mut(&mut point),
    );
    point
}

unsafe fn visible(child: HWND) -> bool {
    // A page transaction may temporarily disable parent redraw and effective visibility.
    GetWindowLongW(child, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0
}

unsafe fn steps(viewport: HWND) -> Result<[HWND; 2]> {
    let id = i32::from(OPACITY) * 4;
    Ok([
        GetDlgItem(Some(viewport), id + 1)?,
        GetDlgItem(Some(viewport), id + 2)?,
    ])
}

pub(super) unsafe fn install_steps(viewport: HWND) -> Result<()> {
    let [up, down] = steps(viewport)?;
    SetWindowSubclass(up, Some(step_proc), STEP_SUBCLASS, 0).ok()?;
    if let Err(err) = SetWindowSubclass(down, Some(step_proc), STEP_SUBCLASS, 0).ok() {
        let _ = RemoveWindowSubclass(up, Some(step_proc), STEP_SUBCLASS);
        return Err(err);
    }
    Ok(())
}

// The first projection predates our subclasses. Apply the same geometry once on attachment.
pub(super) unsafe fn arrange(edit: HWND, viewport: HWND) {
    let (Some(row), Ok(buttons)) = (Row::get(viewport), steps(viewport)) else {
        return;
    };
    let mut rc = RECT::default();
    if GetWindowRect(edit, &mut rc).is_err() {
        return;
    }
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;
    let _ = SetWindowPos(
        edit,
        None,
        0,
        0,
        row.edit_width(),
        rc.bottom - rc.top,
        flags | SWP_NOMOVE,
    );
    for step in buttons {
        let _ = SetWindowPos(
            step,
            None,
            row.step_left(),
            origin(step, viewport).y,
            0,
            0,
            flags | SWP_NOSIZE,
        );
    }
    let _ = InvalidateRect(Some(viewport), None, false);
}

pub(super) unsafe fn resize_edit(edit: HWND, pos: &mut WINDOWPOS) {
    if !pos.flags.contains(SWP_NOSIZE) {
        if let Some(row) = GetParent(edit).ok().and_then(|vp| Row::get(vp)) {
            pos.cx = row.edit_width();
        }
    }
}

unsafe extern "system" fn step_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING && lp.0 != 0 {
        let pos = &mut *(lp.0 as *mut WINDOWPOS);
        if !pos.flags.contains(SWP_NOMOVE) {
            if let Some(row) = GetParent(hwnd).ok().and_then(|vp| Row::get(vp)) {
                pos.x = row.step_left();
            }
        }
    } else if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(step_proc), id);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(super) unsafe fn place(edit: HWND, viewport: HWND, button: HWND) {
    let Some(row) = Row::get(viewport) else {
        return;
    };
    let mut rc = RECT::default();
    if GetWindowRect(button, &mut rc).is_err() {
        return;
    }
    let left = row.lock_left();
    let top = origin(edit, viewport).y - row.gap;
    let show = visible(edit);
    if origin(button, viewport) == (POINT { x: left, y: top })
        && rc.right - rc.left == row.side
        && rc.bottom - rc.top == row.side
        && visible(button) == show
    {
        return;
    }
    let visibility = if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
    let _ = SetWindowPos(
        button,
        None,
        left,
        top,
        row.side,
        row.side,
        SWP_NOZORDER | SWP_NOACTIVATE | visibility,
    );
}

pub(super) unsafe fn paint_end(viewport: HWND, dc: HDC) {
    let Ok(button) = GetDlgItem(Some(viewport), LOCK_CTRL_ID) else {
        return;
    };
    if !visible(button) {
        return;
    }
    let Some(row) = Row::get(viewport) else {
        return;
    };
    let y = origin(button, viewport).y;
    let top = y.max(0);
    let bottom = (y + row.side).min(row.height);
    if top >= bottom {
        return;
    }
    // The mini-ui shell still spans the viewport. Move only its already-rendered percent and
    // rounded right edge within the backing DC, preserving native theme, font and focus cues.
    for (src, dst, width) in [
        (
            row.width - row.step - row.suffix,
            row.step_left() - row.suffix,
            row.suffix,
        ),
        (row.width - row.gap, row.number_right() - row.gap, row.gap),
    ] {
        let _ = BitBlt(
            dc,
            dst,
            top,
            width,
            bottom - top,
            Some(dc),
            src,
            top,
            SRCCOPY,
        );
    }
    crate::desktop::modal_shell::aa::fill(
        dc,
        RECT {
            left: row.number_right(),
            right: row.width,
            top,
            bottom,
        },
        crate::desktop::strip_theme::current().colors().panel,
    );
}
