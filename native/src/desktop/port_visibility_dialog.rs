//! Themed port visibility modal with one-click inline [默认 | 显示 | 隐藏] pills per row.
//! Holds an isolated draft only; neither borrows Application nor mutates Workspace inside callbacks.
use super::*;
use crate::desktop::modal_shell::{self, controls::Style};
use crate::win_prelude::gdi::*;
use std::cell::{Cell, RefCell};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_LEFT, VK_RIGHT};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

#[path = "port_visibility_model.rs"]
mod model;
#[path = "port_visibility_template.rs"]
mod template;
pub(super) use model::Model;

const PORTS: u16 = 101;
const MODE: u16 = 102;
const DEFAULT: u16 = 103;
const STATUS: u16 = 104;
const LIST_SUB: usize = 0x504F_5254;
const DWLP_USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);

struct Dialog {
    model: RefCell<Model>,
    accepted: Cell<bool>,
    protected: bool,
    error: RefCell<Option<Error>>,
}

pub(super) unsafe fn show(
    owner: HWND,
    model: Model,
    protected: bool,
) -> Result<Option<crate::workspace::ports::Visibility>> {
    let dialog = Dialog {
        model: RefCell::new(model),
        accepted: Cell::new(false),
        protected,
        error: RefCell::default(),
    };
    let data = template::template();
    let result = DialogBoxIndirectParamW(
        None,
        data.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(&dialog as *const Dialog as isize),
    );
    if let Some(error) = dialog.error.into_inner() {
        return Err(error);
    }
    if result == -1 {
        return Err(Error::from_win32());
    }
    Ok(dialog
        .accepted
        .get()
        .then(|| dialog.model.into_inner().visibility))
}

unsafe fn child(hwnd: HWND, id: u16) -> HWND {
    GetDlgItem(Some(hwnd), id as i32).unwrap_or_default()
}

unsafe fn selected(hwnd: HWND, id: u16, message: u32) -> Option<usize> {
    usize::try_from(SendMessageW(child(hwnd, id), message, None, None).0).ok()
}

unsafe fn apply_mode_edit(hwnd: HWND, dialog: &Dialog, index: usize, mode: usize) {
    let valid = dialog.model.borrow_mut().edit(index, mode).is_ok();
    let _ = SetWindowTextW(
        child(hwnd, STATUS),
        &HSTRING::from(if valid {
            ""
        } else {
            crate::ui_text::text("port-limit-exceeded")
        }),
    );
    refresh(hwnd, dialog);
    let _ = InvalidateRect(Some(child(hwnd, PORTS)), None, false);
}

unsafe fn refresh(hwnd: HWND, dialog: &Dialog) {
    let Some(index) = selected(hwnd, PORTS, LB_GETCURSEL) else {
        return;
    };
    let (mode, default) = {
        let model = dialog.model.borrow();
        let Some(row) = model.rows.get(index) else {
            return;
        };
        (model.mode(index).unwrap(), row.default_visible)
    };
    SendMessageW(child(hwnd, MODE), CB_SETCURSEL, Some(WPARAM(mode)), None);
    let _ = SetWindowTextW(
        child(hwnd, DEFAULT),
        &HSTRING::from(if default {
            crate::ui_text::text("port-default-visible")
        } else {
            crate::ui_text::text("port-default-hidden")
        }),
    );
}

unsafe fn pill_bounds(rc: RECT, pill_idx: usize, hwnd: HWND) -> RECT {
    let w = modal_shell::px(hwnd, 54);
    let gap = modal_shell::px(hwnd, 4);
    let total = w * 3 + gap * 2;
    let x0 = rc.right - modal_shell::px(hwnd, 12) - total + (pill_idx as i32) * (w + gap);
    let pad_y = modal_shell::px(hwnd, 8);
    RECT {
        left: x0,
        top: rc.top + pad_y,
        right: x0 + w,
        bottom: rc.bottom - pad_y,
    }
}

unsafe extern "system" fn list_proc(
    list: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    raw: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(list, Some(list_proc), id);
        return DefSubclassProc(list, msg, wp, lp);
    }
    if msg == WM_KEYDOWN && [VK_LEFT.0 as usize, VK_RIGHT.0 as usize].contains(&wp.0) {
        if let Ok(parent) = GetParent(list) {
            let dialog = &*(raw as *const Dialog);
            if let Some(row) = selected(parent, PORTS, LB_GETCURSEL) {
                let current = dialog.model.borrow().mode(row);
                if let Some(current) = current {
                    let delta = if wp.0 == VK_LEFT.0 as usize { 2 } else { 1 };
                    apply_mode_edit(parent, dialog, row, (current + delta) % 3);
                }
            }
        }
        return LRESULT(0);
    }
    if msg == WM_LBUTTONDOWN {
        let hit = SendMessageW(list, LB_ITEMFROMPOINT, None, Some(lp)).0 as usize;
        if (hit >> 16) == 0 {
            let row = hit & 0xffff;
            let mut item_rc = RECT::default();
            if SendMessageW(
                list,
                LB_GETITEMRECT,
                Some(WPARAM(row)),
                Some(LPARAM(&mut item_rc as *mut _ as isize)),
            )
            .0 != LB_ERR as isize
            {
                let pt = POINT {
                    x: lp.0 as i16 as i32,
                    y: (lp.0 >> 16) as i16 as i32,
                };
                for m in 0..3 {
                    if PtInRect(&pill_bounds(item_rc, m, list), pt).as_bool() {
                        let _ = SetFocus(Some(list));
                        SendMessageW(list, LB_SETCURSEL, Some(WPARAM(row)), None);
                        if let Ok(parent) = GetParent(list) {
                            apply_mode_edit(parent, &*(raw as *const Dialog), row, m);
                        }
                        return LRESULT(0);
                    }
                }
            }
        }
    }
    DefSubclassProc(list, msg, wp, lp)
}

unsafe fn draw_port_row(item: &DRAWITEMSTRUCT, dialog: &Dialog) {
    let rc = item.rcItem;
    let selected_row = item.itemState.0 & ODS_SELECTED.0 != 0;
    let hwnd = item.hwndItem;
    let px = |n| modal_shell::px(hwnd, n);
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, rc, |dc| {
        use neuro_mini_ui::theme::{Face, Interaction};
        let theme = crate::desktop::strip_theme::current();
        let c = theme.colors();
        modal_shell::aa::fill(dc, rc, c.background);
        if item.itemID != u32::MAX {
            let idx = item.itemID as usize;
            let info = {
                let m = dialog.model.borrow();
                m.rows
                    .get(idx)
                    .map(|r| (r.label.clone(), m.mode(idx).unwrap_or(0)))
            };
            if let Some((lbl, active_mode)) = info {
                let card = RECT {
                    top: rc.top + px(2),
                    bottom: rc.bottom - px(2),
                    ..rc
                };
                modal_shell::aa::rounded(
                    dc,
                    card,
                    px(10),
                    c.panel,
                    if selected_row { c.accent } else { c.line },
                );
                let first = pill_bounds(rc, 0, hwnd);
                let last = pill_bounds(rc, 2, hwnd);
                modal_shell::segments::track(
                    hwnd,
                    dc,
                    modal_shell::aa::inset(
                        RECT {
                            right: last.right,
                            ..first
                        },
                        -px(3),
                    ),
                );
                let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
                let ui_font = if font.0 == 0 {
                    GetStockObject(DEFAULT_GUI_FONT)
                } else {
                    HGDIOBJ(font.0 as _)
                };
                // The stock monospace font cannot render international port
                // names; use the dialog's Unicode font for those rows.
                let old_f = SelectObject(
                    dc,
                    if lbl.is_ascii() {
                        GetStockObject(ANSI_FIXED_FONT)
                    } else {
                        ui_font
                    },
                );
                let _ = SetBkMode(dc, TRANSPARENT);
                let _ = SetTextColor(dc, modal_shell::bgr(c.text));
                let first_pill = pill_bounds(rc, 0, item.hwndItem);
                let mut text_rc = rc;
                text_rc.left += modal_shell::px(item.hwndItem, 8);
                text_rc.right =
                    (first_pill.left - modal_shell::px(item.hwndItem, 6)).max(text_rc.left);
                let mut wchars: Vec<u16> = lbl.encode_utf16().collect();
                if !wchars.is_empty() {
                    DrawTextW(
                        dc,
                        &mut wchars,
                        &mut text_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
                SelectObject(dc, ui_font);
                let keys = ["port-use-default", "port-visible", "port-hidden"];
                for (m, key) in keys.into_iter().enumerate() {
                    let mut pr = pill_bounds(rc, m, item.hwndItem);
                    let on = active_mode == m;
                    let style =
                        theme.style(Face::Segment { selected: on }, Interaction::Idle, false);
                    if on {
                        modal_shell::aa::rounded(dc, pr, px(7), style.fill, style.edge);
                    }
                    let _ = SetTextColor(dc, modal_shell::bgr(style.ink));
                    let mut ptxt: Vec<u16> = crate::ui_text::text(key).encode_utf16().collect();
                    DrawTextW(
                        dc,
                        &mut ptxt,
                        &mut pr,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
                let _ = SelectObject(dc, old_f);
            }
        }
        Ok(())
    });
}

unsafe fn init(hwnd: HWND, dialog: &Dialog) -> Result<()> {
    SetWindowDisplayAffinity(
        hwnd,
        if dialog.protected {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        },
    )?;
    use crate::desktop::strip_theme::modeless;
    modeless::attach_with_refresh(hwnd, |root| {
        crate::desktop::surface_control_colors::scrollbar(child(root, PORTS));
    })?;
    modal_shell::install(hwnd, &[], &[MODE as i32], &[IDOK.0, IDCANCEL.0])?;
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
    crate::desktop::tool_panel::font::update(hwnd, dpi)?;
    let list = child(hwnd, PORTS);
    SendMessageW(
        list,
        LB_SETITEMHEIGHT,
        Some(WPARAM(0)),
        Some(LPARAM(modal_shell::px(hwnd, 40) as isize)),
    );
    let _ = SetWindowSubclass(
        list,
        Some(list_proc),
        LIST_SUB,
        (dialog as *const Dialog) as usize,
    );

    let labels: Vec<_> = dialog
        .model
        .borrow()
        .rows
        .iter()
        .map(|r| r.label.clone())
        .collect();
    for label in labels {
        if SendMessageW(
            list,
            LB_ADDSTRING,
            None,
            Some(LPARAM(HSTRING::from(label).as_ptr() as isize)),
        )
        .0 < 0
        {
            return Err(Error::from(E_OUTOFMEMORY));
        }
    }
    for label in ["port-use-default", "port-visible", "port-hidden"].map(crate::ui_text::text) {
        if SendMessageW(
            child(hwnd, MODE),
            CB_ADDSTRING,
            None,
            Some(LPARAM(HSTRING::from(label).as_ptr() as isize)),
        )
        .0 < 0
        {
            return Err(Error::from(E_OUTOFMEMORY));
        }
    }
    SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), None);
    SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
    fonts(hwnd);
    refresh(hwnd, dialog);
    Ok(())
}

unsafe fn fonts(hwnd: HWND) {
    for id in [
        PORTS,
        MODE,
        DEFAULT,
        STATUS,
        IDOK.0 as u16,
        IDCANCEL.0 as u16,
    ] {
        SendMessageW(
            child(hwnd, id),
            WM_SETFONT,
            Some(WPARAM(
                crate::desktop::tool_panel::font::object(hwnd).0 as usize,
            )),
            Some(LPARAM(1)),
        );
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    std::panic::catch_unwind(|| dispatch(hwnd, msg, wp, lp)).unwrap_or(0)
}

unsafe fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(r) = modal_shell::handle_chrome(
        hwnd,
        msg,
        wp,
        lp,
        &template::CARDS,
        Some(template::FOOTER_Y),
    ) {
        return r;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, DWLP_USER, lp.0);
    }
    let pointer = GetWindowLongPtrW(hwnd, DWLP_USER) as *const Dialog;
    if pointer.is_null() {
        return 0;
    }
    let dialog = &*pointer;
    if msg == WM_NCDESTROY {
        crate::desktop::tool_panel::font::release(hwnd);
        SetWindowLongPtrW(hwnd, DWLP_USER, 0);
        return 0;
    }
    match msg {
        WM_INITDIALOG => {
            if let Err(error) = init(hwnd, dialog) {
                *dialog.error.borrow_mut() = Some(error);
                let _ = EndDialog(hwnd, 0);
            } else {
                #[cfg(test)]
                tests::initialized(hwnd);
            }
            1
        }
        WM_CLOSE => {
            let _ = EndDialog(hwnd, 0);
            1
        }
        WM_DPICHANGED if lp.0 != 0 => {
            let rect = *(lp.0 as *const RECT);
            if let Err(error) = crate::desktop::tool_panel::font::update(hwnd, wp.0 as u16 as u32) {
                *dialog.error.borrow_mut() = Some(error);
                let _ = EndDialog(hwnd, 0);
            } else {
                fonts(hwnd);
                SendMessageW(
                    child(hwnd, PORTS),
                    LB_SETITEMHEIGHT,
                    Some(WPARAM(0)),
                    Some(LPARAM(modal_shell::px(hwnd, 40) as isize)),
                );
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
            1
        }
        WM_COMMAND => {
            let id = wp.0 as u16;
            let code = (wp.0 >> 16) as u32;
            if id == IDCANCEL.0 as u16 {
                let _ = EndDialog(hwnd, 0);
            } else if id == IDOK.0 as u16 {
                dialog.accepted.set(true);
                let _ = EndDialog(hwnd, 1);
            } else if id == PORTS && code == LBN_SELCHANGE {
                refresh(hwnd, dialog);
                let _ = InvalidateRect(Some(child(hwnd, PORTS)), None, false);
            } else if id == MODE && code == CBN_SELCHANGE {
                if let (Some(index), Some(mode)) = (
                    selected(hwnd, PORTS, LB_GETCURSEL),
                    selected(hwnd, MODE, CB_GETCURSEL),
                ) {
                    apply_mode_edit(hwnd, dialog, index, mode);
                }
            }
            1
        }
        WM_DRAWITEM if lp.0 != 0 => {
            let item = &*(lp.0 as *const DRAWITEMSTRUCT);
            if item.CtlID == PORTS as u32 {
                draw_port_row(item, dialog);
            } else {
                let style = if item.CtlID == IDOK.0 as u32 {
                    Style::Primary
                } else {
                    Style::Ghost
                };
                modal_shell::controls::draw(item, style, modal_shell::BG_FOOTER);
            }
            1
        }
        _ => 0,
    }
}

#[cfg(test)]
#[path = "port_visibility_dialog_tests.rs"]
mod tests;
