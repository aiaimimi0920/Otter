//! Native layout/rendering for the baseline 250x300 search menu; picker still owns catalog, authorization, and creation transactions.
use super::*;
use crate::desktop::{
    modal_shell::{bgr, px},
    strip_theme, surface_control_colors,
};
use crate::win_prelude::gdi::*;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_HOTLIGHT, ODS_SELECTED, WM_MOUSELEAVE,
};
#[path = "art_picker_paint.rs"]
mod appearance;

pub(super) unsafe fn visible(hwnd: HWND, id: i32, shown: bool) {
    let child = GetDlgItem(Some(hwnd), id).unwrap_or_default();
    if (GetWindowLongW(child, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0) != shown {
        let _ = ShowWindow(child, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}
pub(super) unsafe fn position(hwnd: HWND, owner: HWND) -> Result<()> {
    let mut anchor = RECT::default();
    GetWindowRect(owner, &mut anchor)?;
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(
        MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    )
    .ok()?;
    let dpi = GetDpiForWindow(owner).max(96) as i32;
    let width = (250 * dpi / 96).min(monitor.rcWork.right - monitor.rcWork.left);
    let height = (300 * dpi / 96).min(monitor.rcWork.bottom - monitor.rcWork.top);
    let x = ((i64::from(anchor.left) + i64::from(anchor.right) - i64::from(width)) / 2) as i32;
    let y = ((i64::from(anchor.top) + i64::from(anchor.bottom) - i64::from(height)) / 2) as i32;
    SetWindowPos(
        hwnd,
        None,
        x.clamp(monitor.rcWork.left, monitor.rcWork.right - width),
        y.clamp(monitor.rcWork.top, monitor.rcWork.bottom - height),
        width,
        height,
        SWP_NOACTIVATE | SWP_NOZORDER,
    )?;
    layout(hwnd, false)
}
pub(super) unsafe fn layout(hwnd: HWND, id_rows: bool) -> Result<()> {
    let dpi = GetDpiForWindow(hwnd).max(96);
    desktop::tool_panel::font::update(hwnd, dpi)?;
    let font = desktop::tool_panel::font::object(hwnd);
    let px = |n: i32| (n * dpi as i32 + 48) / 96;
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    let width = rect.right;
    let height = rect.bottom;
    for (id, x, y, w, h) in [
        // Borderless EDIT and the real clear button share a parent-painted focus frame.
        (SEARCH, px(37), px(13), (width - px(106)).max(1), px(19)),
        (CLEAR, width - px(66), px(10), px(24), px(24)),
        (IDCANCEL.0, width - px(34), px(8), px(28), px(28)),
        (
            LIST,
            px(5),
            px(50),
            (width - px(10)).max(1),
            (height - px(55)).max(1),
        ),
        (STATUS, px(8), px(95), (width - px(16)).max(1), px(38)),
        (REFRESH, px(54), px(137), (width - px(108)).max(1), px(30)),
        (SETTINGS, px(54), px(175), (width - px(108)).max(1), px(30)),
    ] {
        let control = GetDlgItem(Some(hwnd), id)?;
        SendMessageW(
            control,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(0)),
        );
        SetWindowPos(
            control,
            None,
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
        )?;
    }
    row_height(GetDlgItem(Some(hwnd), LIST)?, id_rows);
    round(hwnd)
}

pub(super) unsafe fn row_height(list: HWND, id_rows: bool) {
    let height = px(list, if id_rows { 44 } else { 30 });
    SendMessageW(
        list,
        LB_SETITEMHEIGHT,
        Some(WPARAM(0)),
        Some(LPARAM(height as isize)),
    );
}

/// The shared frame refresh preserves our region. Never re-layout or rebuild the list here.
pub(super) unsafe fn refresh_theme(hwnd: HWND) {
    if let Ok(list) = GetDlgItem(Some(hwnd), LIST) {
        surface_control_colors::scrollbar(list);
    }
}

fn search_box(h: HWND, width: i32) -> RECT {
    RECT {
        left: px(h, 8),
        top: px(h, 7),
        right: width - px(h, 39),
        bottom: px(h, 37),
    }
}

/// The glyph and padding act as part of the field, without replacing the EDIT's hit testing.
pub(super) unsafe fn focus_search(h: HWND, lp: LPARAM) -> bool {
    let point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let mut bounds = RECT::default();
    if GetClientRect(h, &mut bounds).is_err()
        || !PtInRect(&search_box(h, bounds.right), point).as_bool()
    {
        return false;
    }
    let Ok(edit) = GetDlgItem(Some(h), SEARCH) else {
        return false;
    };
    let _ = SetFocus(Some(edit));
    true
}

unsafe fn round(hwnd: HWND) -> Result<()> {
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds)?;
    let d = px(hwnd, 16);
    let region = CreateRoundRectRgn(0, 0, bounds.right + 1, bounds.bottom + 1, d, d);
    if region.is_invalid() {
        return Err(Error::from_win32());
    }
    if SetWindowRgn(hwnd, Some(region), false) == 0 {
        let error = Error::from_win32();
        let _ = DeleteObject(HGDIOBJ(region.0));
        return Err(error);
    }
    Ok(())
}

pub(super) fn reason(ui: &Ui<'_>, index: usize, enabled: bool) -> &'static str {
    if !enabled {
        crate::ui_text::text("art-picker-disabled")
    } else if (ui.context.allowed)(index) {
        ""
    } else if ui.context.origin.is_none() {
        crate::ui_text::text("art-picker-service-required")
    } else {
        crate::ui_text::text("art-picker-unavailable")
    }
}

pub(super) unsafe fn move_selection(edit: HWND, wp: WPARAM) -> bool {
    let delta = if wp.0 == VK_DOWN.0 as usize {
        1
    } else if wp.0 == VK_UP.0 as usize {
        -1
    } else {
        return false;
    };
    if [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(|key| GetKeyState(key.0 as i32) < 0)
    {
        return false;
    }
    let Ok(list) = GetParent(edit).and_then(|h| GetDlgItem(Some(h), LIST)) else {
        return false;
    };
    let count = SendMessageW(list, LB_GETCOUNT, None, None).0;
    if count <= 0 {
        return false;
    }
    let row = SendMessageW(list, LB_GETCURSEL, None, None).0;
    let next = (row + delta).clamp(0, count - 1);
    SendMessageW(list, LB_SETCURSEL, Some(WPARAM(next as usize)), None);
    true
}

pub(super) unsafe fn hover(list: HWND, ui: &Ui<'_>, msg: u32, lp: LPARAM) {
    let next = match msg {
        WM_MOUSEMOVE => row_at(list, lp),
        WM_MOUSELEAVE | WM_VSCROLL | WM_MOUSEWHEEL | WM_KEYDOWN | WM_CANCELMODE => None,
        _ => return,
    };
    let old = ui.hovered.replace(next);
    if next == old {
        return;
    }
    if old.is_none() {
        let mut event = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: list,
            ..Default::default()
        };
        if TrackMouseEvent(&mut event).is_err() {
            ui.hovered.set(None);
            return;
        }
    }
    let _ = InvalidateRect(Some(list), None, false);
}

pub(super) unsafe fn paint(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    ui: &Ui<'_>,
) -> Option<isize> {
    if msg == WM_ERASEBKGND {
        return Some(1);
    }
    if msg == WM_PAINT || (msg == WM_PRINT && wp.0 != 0 && lp.0 & PRF_CLIENT as isize != 0) {
        let mut ps = PAINTSTRUCT::default();
        let dc = if msg == WM_PAINT {
            BeginPaint(hwnd, &mut ps)
        } else {
            HDC(wp.0 as _)
        };
        let result =
            neuro_mini_ui::paint_batch::window(hwnd, dc, |out| appearance::root(hwnd, out, ui));
        if msg == WM_PAINT {
            let _ = EndPaint(hwnd, &ps);
        }
        if let Err(error) = result {
            *ui.error.borrow_mut() = Some(error);
            let _ = EndDialog(hwnd, 0);
        }
        return Some(1);
    }
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let result = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
            let mut item = *item;
            item.hDC = dc;
            appearance::draw(&item, ui);
            Ok(())
        });
        if let Err(error) = result {
            *ui.error.borrow_mut() = Some(error);
            let _ = EndDialog(hwnd, 0);
        }
        return Some(1);
    }
    if msg == WM_CTLCOLOREDIT {
        return surface_control_colors::paint(HDC(wp.0 as _)).map(|value| value.0);
    }
    if matches!(
        msg,
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN
    ) {
        let c = strip_theme::current().colors();
        let ink = if msg == WM_CTLCOLORSTATIC && ui.frame.borrow().failure.is_some() {
            neuro_mini_ui::theme::Feedback::Danger.ink(strip_theme::current())
        } else {
            c.muted
        };
        let background = if msg == WM_CTLCOLORBTN && GetDlgCtrlID(HWND(lp.0 as _)) == CLEAR {
            c.field
        } else {
            c.background
        };
        return Some(surface_control_colors::brush(HDC(wp.0 as _), bgr(background), bgr(ink)).0);
    }
    None
}
