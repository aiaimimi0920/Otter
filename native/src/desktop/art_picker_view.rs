//! Native layout/rendering for the baseline 250x300 search menu; picker still owns catalog, authorization, and creation transactions.
use super::*;
use crate::desktop::modal_shell;
use windows::Win32::{Graphics::Gdi::*, UI::Controls::*};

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
    layout(hwnd)
}
pub(super) unsafe fn layout(hwnd: HWND) -> Result<()> {
    let dpi = GetDpiForWindow(hwnd).max(96);
    desktop::tool_panel::font::update(hwnd, dpi)?;
    let font = desktop::tool_panel::font::object(hwnd);
    let px = |n: i32| n * dpi as i32 / 96;
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect)?;
    let width = rect.right;
    let height = rect.bottom;
    for (id, x, y, w, h) in [
        (SEARCH, px(8), px(8), (width - px(76)).max(1), px(22)),
        (CLEAR, width - px(62), px(6), px(24), px(24)),
        (IDCANCEL.0, width - px(32), px(4), px(28), px(28)),
        (
            LIST,
            px(4),
            px(40),
            (width - px(8)).max(1),
            (height - px(44)).max(1),
        ),
        (STATUS, px(8), px(58), (width - px(16)).max(1), px(32)),
        (REFRESH, px(40), px(96), (width - px(80)).max(1), px(28)),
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
    SendMessageW(
        GetDlgItem(Some(hwnd), LIST)?,
        LB_SETITEMHEIGHT,
        Some(WPARAM(0)),
        Some(LPARAM(px(30) as isize)),
    );
    let _ = modal_shell::install(hwnd, &[SEARCH], &[], &[]);
    let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, px(16), px(16));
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
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let result = neuro_mini_ui::paint_batch::window(hwnd, dc, |out| {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect)?;
            SetDCBrushColor(out, modal_shell::bgr(modal_shell::bg_modal()));
            FillRect(out, &rect, HBRUSH(GetStockObject(DC_BRUSH).0));
            SetDCBrushColor(out, modal_shell::bgr(modal_shell::BORDER_OUTER));
            FrameRect(out, &rect, HBRUSH(GetStockObject(DC_BRUSH).0));
            Ok(())
        });
        let _ = EndPaint(hwnd, &ps);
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
            draw(&item, ui);
            Ok(())
        });
        if let Err(error) = result {
            *ui.error.borrow_mut() = Some(error);
            let _ = EndDialog(hwnd, 0);
        }
        return Some(1);
    }
    if matches!(msg, WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX) {
        let dc = HDC(wp.0 as *mut _);
        let bg = modal_shell::bgr(modal_shell::bg_modal());
        SetTextColor(dc, modal_shell::bgr(modal_shell::text_muted()));
        SetBkColor(dc, bg);
        SetDCBrushColor(dc, bg);
        return Some(GetStockObject(DC_BRUSH).0 as isize);
    }
    None
}
unsafe fn draw(item: &DRAWITEMSTRUCT, ui: &Ui<'_>) {
    let list = item.CtlID == LIST as u32;
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    SetDCBrushColor(item.hDC, modal_shell::bgr(modal_shell::bg_modal()));
    FillRect(item.hDC, &item.rcItem, brush);
    if list && item.itemID == u32::MAX {
        return;
    }
    let allowed = !list || (ui.context.allowed)(item.itemData);
    let selected = item.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0;
    let mut rect = item.rcItem;
    if list {
        rect.bottom -= (2 * GetDpiForWindow(item.hwndItem).max(96) / 96) as i32;
    }
    let fill_rgb = if !allowed {
        0x151921
    } else if selected {
        0x273120
    } else {
        modal_shell::BG_CARD
    };
    let pen = HPEN(GetStockObject(DC_PEN).0);
    let ob = SelectObject(item.hDC, HGDIOBJ(brush.0));
    let op = SelectObject(item.hDC, HGDIOBJ(pen.0));
    SetDCBrushColor(item.hDC, modal_shell::bgr(fill_rgb));
    SetDCPenColor(
        item.hDC,
        modal_shell::bgr(if selected && allowed {
            modal_shell::accent()
        } else {
            modal_shell::BORDER_CARD
        }),
    );
    let r = modal_shell::px(item.hwndItem, 6);
    let _ = RoundRect(item.hDC, rect.left, rect.top, rect.right, rect.bottom, r, r);
    let _ = SelectObject(item.hDC, ob);
    let _ = SelectObject(item.hDC, op);
    SetTextColor(
        item.hDC,
        modal_shell::bgr(if !allowed {
            modal_shell::text_muted()
        } else if selected {
            modal_shell::accent()
        } else {
            modal_shell::text_main()
        }),
    );
    SetBkMode(item.hDC, TRANSPARENT);
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    let old = SelectObject(item.hDC, HGDIOBJ(font.0 as *mut _));
    let label = if list {
        ui.context
            .catalog
            .as_ref()
            .and_then(|c| c.handshake.capability(item.itemData))
            .map(|art| {
                format!(
                    "{}{}",
                    art.label,
                    if !art.enabled {
                        crate::ui_text::text("art-picker-disabled")
                    } else if !allowed && ui.context.origin.is_none() {
                        crate::ui_text::text("art-picker-service-required")
                    } else if !allowed {
                        crate::ui_text::text("art-picker-unavailable")
                    } else {
                        ""
                    }
                )
            })
            .unwrap_or_default()
    } else if item.CtlID == CLEAR as u32 || item.CtlID == IDCANCEL.0 as u32 {
        "✕".into()
    } else {
        text(item.hwndItem)
    };
    rect.left += 8;
    rect.right -= 8;
    DrawTextW(
        item.hDC,
        &mut label.encode_utf16().collect::<Vec<_>>(),
        &mut rect,
        DT_VCENTER
            | DT_SINGLELINE
            | DT_NOPREFIX
            | DT_END_ELLIPSIS
            | if list { DT_LEFT } else { DT_CENTER },
    );
    if item.itemState.0 & ODS_FOCUS.0 != 0 {
        SetDCBrushColor(item.hDC, modal_shell::bgr(modal_shell::accent()));
        FrameRect(item.hDC, &item.rcItem, brush);
    }
    SelectObject(item.hDC, old);
}
