//! Synchronous owned catalog picker: real EDIT/LISTBOX, IME precedence, no draft recreation on DPI changes, and intent delivered only after exit.
use super::*;
#[path = "art_picker_refresh.rs"]
mod loading;
pub(in crate::desktop) use loading::Frame;
use std::cell::{Cell, RefCell};
use windows::core::{w, Error, HSTRING};
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETLIMITTEXT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[path = "art_picker_template.rs"]
mod template;
#[cfg(test)]
#[path = "art_picker_dialog_tests.rs"]
pub(in crate::desktop) mod tests;
#[path = "art_picker_view.rs"]
mod view;
const SEARCH: i32 = 1001;
const LIST: i32 = 1002;
const STATUS: i32 = 1003;
const REFRESH: i32 = 1004;
const CLEAR: i32 = 1005;
const SETTINGS: i32 = 1006;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
pub(in crate::desktop) enum Outcome {
    Cancel,
    Settings,
    Updated(usize, Rc<Loaded>),
    Select(usize),
}
struct Ui<'a> {
    frame: RefCell<Frame>,
    context: Context<'a>,
    result: RefCell<Outcome>,
    error: RefCell<Option<Error>>,
    composing: Cell<u8>,
    pressed: Cell<Option<(usize, POINT)>>,
    hovered: Cell<Option<usize>>,
    id_rows: Cell<bool>,
}
/// Borrow for synchronous display; reuse only catalog UI, without fabricating document State or execution authorization for Live.
pub(in crate::desktop) struct Context<'a> {
    pub initial: Frame,
    pub step: &'a dyn Fn(bool) -> Frame,
    pub origin: Option<String>,
    pub allowed: &'a dyn Fn(usize) -> bool,
    pub session_end: &'a Rc<desktop::session_end::Control>,
    pub protected: bool,
}
pub(in crate::desktop) unsafe fn show(
    owner: HWND,
    state: &State,
    snapshot: &model::Snapshot,
) -> Result<Outcome> {
    show_with(
        owner,
        Context {
            initial: Frame::capture(&state.catalog),
            step: &|start| Frame::step(&state.catalog, start),
            origin: snapshot.origin.clone(),
            allowed: &|index| {
                model::route(
                    state.catalog.borrow().loaded.as_deref(),
                    index,
                    &snapshot.origin,
                    &state.authorization.borrow(),
                )
                .is_some()
            },
            session_end: &state.session_end,
            protected: state.capture_protection_requested.get(),
        },
    )
}
pub(in crate::desktop) unsafe fn show_with(owner: HWND, context: Context<'_>) -> Result<Outcome> {
    let ui = Ui {
        frame: RefCell::new(context.initial.clone()),
        context,
        result: RefCell::new(Outcome::Cancel),
        error: RefCell::new(None),
        composing: Cell::new(0),
        pressed: Cell::new(None),
        hovered: Cell::new(None),
        id_rows: Cell::new(false),
    };
    let template = template::template();
    let result = DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(&ui as *const _ as isize),
    );
    if let Some(error) = ui.error.into_inner() {
        return Err(error);
    }
    if result == -1 {
        return Err(Error::from_win32());
    }
    Ok(ui.result.into_inner())
}
unsafe fn selected(hwnd: HWND) -> Option<usize> {
    let list = GetDlgItem(Some(hwnd), LIST).ok()?;
    let row = SendMessageW(list, LB_GETCURSEL, None, None).0;
    if row < 0 {
        return None;
    }
    usize::try_from(SendMessageW(list, LB_GETITEMDATA, Some(WPARAM(row as usize)), None).0).ok()
}
unsafe fn text(hwnd: HWND) -> String {
    let mut text = [0u16; 257];
    let count = GetWindowTextW(hwnd, &mut text).max(0) as usize;
    String::from_utf16_lossy(&text[..count])
}
unsafe fn refresh(hwnd: HWND, ui: &Ui<'_>) {
    let list = GetDlgItem(Some(hwnd), LIST).unwrap_or_default();
    let query = text(GetDlgItem(Some(hwnd), SEARCH).unwrap_or_default());
    let needle = query.trim().to_lowercase();
    let mut id_rows = false;
    let _redraw = neuro_mini_ui::paint_batch::Hold::new(hwnd);
    let list_redraw = neuro_mini_ui::paint_batch::Hold::new(list);
    ui.pressed.set(None);
    ui.hovered.set(None);
    SendMessageW(list, LB_RESETCONTENT, None, None);
    let displayed = ui.frame.borrow().displayed();
    if let Some(catalog) = &displayed {
        let matches = model::search(Some(catalog), &query);
        // A fixed-height LISTBOX needs a uniform second line when only the ID matched.
        id_rows = !needle.is_empty()
            && matches.iter().any(|&i| {
                catalog
                    .handshake
                    .capability(i)
                    .is_some_and(|art| !art.label.to_lowercase().contains(&needle))
            });
        for index in matches {
            let Some(art) = catalog.handshake.capability(index) else {
                continue;
            };
            let suffix = view::reason(ui, index, art.enabled);
            let label = HSTRING::from(if id_rows {
                format!("{} ({}){}", art.label, art.id, suffix)
            } else {
                format!("{}{}", art.label, suffix)
            });
            let row = SendMessageW(
                list,
                LB_ADDSTRING,
                None,
                Some(LPARAM(label.as_ptr() as isize)),
            )
            .0;
            if row >= 0 {
                SendMessageW(
                    list,
                    LB_SETITEMDATA,
                    Some(WPARAM(row as usize)),
                    Some(LPARAM(index as isize)),
                );
            }
        }
    }
    if ui.id_rows.replace(id_rows) != id_rows {
        view::row_height(list, id_rows);
    }
    SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), None);
    drop(list_redraw);
    update(hwnd, ui);
}
unsafe fn update(hwnd: HWND, ui: &Ui<'_>) {
    view::visible(
        hwnd,
        CLEAR,
        !text(GetDlgItem(Some(hwnd), SEARCH).unwrap_or_default()).is_empty(),
    );
    let frame = ui.frame.borrow().clone();
    let status = frame.status(selected(hwnd).is_none());
    let empty = SendMessageW(
        GetDlgItem(Some(hwnd), LIST).unwrap_or_default(),
        LB_GETCOUNT,
        None,
        None,
    )
    .0 == 0;
    view::visible(hwnd, LIST, !empty);
    view::visible(hwnd, STATUS, empty);
    view::visible(hwnd, REFRESH, empty);
    let _ = EnableWindow(
        GetDlgItem(Some(hwnd), REFRESH).unwrap_or_default(),
        !frame.loading,
    );
    view::visible(hwnd, SETTINGS, empty && frame.failure.is_some());
    let _ = SetWindowTextW(
        GetDlgItem(Some(hwnd), STATUS).unwrap_or_default(),
        &HSTRING::from(status),
    );
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    std::panic::catch_unwind(|| dispatch(hwnd, msg, wp, lp)).unwrap_or_else(|_| {
        let _ = EndDialog(hwnd, 0);
        1
    })
}
unsafe fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, USER, lp.0);
    }
    if msg == WM_NCDESTROY {
        let _ = KillTimer(Some(hwnd), loading::TIMER);
        SetWindowLongPtrW(hwnd, USER, 0);
        desktop::tool_panel::font::release(hwnd);
        return 0;
    }
    let pointer = GetWindowLongPtrW(hwnd, USER) as *const Ui<'_>;
    if pointer.is_null() {
        return 0;
    }
    let ui = &*pointer;
    if msg == WM_INITDIALOG {
        let initialized = (|| -> Result<()> {
            SetWindowDisplayAffinity(
                hwnd,
                if ui.context.protected {
                    WDA_EXCLUDEFROMCAPTURE
                } else {
                    WDA_NONE
                },
            )?;
            // Install once, before position() transfers the rounded region to Windows.
            desktop::strip_theme::modeless::attach_with_refresh(hwnd, view::refresh_theme)?;
            desktop::modal_shell::install(hwnd, &[], &[], &[REFRESH, SETTINGS, CLEAR, IDCANCEL.0])?;
            SendMessageW(
                GetDlgItem(Some(hwnd), SEARCH)?,
                EM_SETLIMITTEXT,
                Some(WPARAM(256)),
                None,
            );
            SendMessageW(
                GetDlgItem(Some(hwnd), SEARCH)?,
                EM_SETCUEBANNER,
                Some(WPARAM(1)),
                Some(LPARAM(
                    HSTRING::from(crate::ui_text::text("art-picker-search")).as_ptr() as isize,
                )),
            );
            for id in [SEARCH, LIST, REFRESH, SETTINGS, CLEAR, IDCANCEL.0] {
                SetWindowSubclass(
                    GetDlgItem(Some(hwnd), id)?,
                    Some(policy),
                    1,
                    pointer as usize,
                )
                .ok()?;
            }
            view::position(hwnd, GetWindow(hwnd, GW_OWNER)?)?;
            loading::initialize(hwnd, ui)?;
            Ok(())
        })();
        if let Err(error) = initialized {
            *ui.error.borrow_mut() = Some(error);
            let _ = EndDialog(hwnd, 0);
        }
        #[cfg(test)]
        {
            let ready = ui.error.borrow().is_none();
            if ready {
                tests::initialized(hwnd);
            }
        }
        return 1;
    }
    if let Some(result) = view::paint(hwnd, msg, wp, lp, ui) {
        return result;
    }
    if msg == WM_DPICHANGED {
        let rect = &*(lp.0 as *const RECT);
        let result = SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .and_then(|_| view::layout(hwnd, ui.id_rows.get()));
        if let Err(error) = result {
            *ui.error.borrow_mut() = Some(error);
            let _ = EndDialog(hwnd, 0);
        }
        return 1;
    }
    // DialogBox has its own nested message pump; reuse the original session input gate instead of relying on outer Application filtering.
    if blocked(ui, msg) {
        return 1;
    }
    if msg == WM_TIMER && wp.0 == loading::TIMER {
        loading::poll(hwnd, ui);
        return 1;
    }
    if msg == WM_LBUTTONDOWN && view::focus_search(hwnd, lp) {
        return 1;
    }
    if msg == WM_COMMAND {
        let id = (wp.0 & 0xffff) as i32;
        let notification = (wp.0 >> 16) as u32;
        if id == SEARCH && notification == EN_CHANGE {
            refresh(hwnd, ui);
            return 1;
        }
        if id == LIST && notification == LBN_SELCHANGE {
            update(hwnd, ui);
            return 1;
        }
        if id == CLEAR {
            let edit = GetDlgItem(Some(hwnd), SEARCH).unwrap_or_default();
            let _ = SetWindowTextW(edit, w!(""));
            let _ = SetFocus(Some(edit));
            ui.composing.set(0);
            return 1;
        }
        if id == IDCANCEL.0 {
            if ui.composing.get() == 0 || lp.0 != 0 {
                let _ = EndDialog(hwnd, 0);
            }
            return 1;
        }
        if id == REFRESH {
            loading::retry(hwnd, ui);
            return 1;
        }
        if id == SETTINGS && ui.frame.borrow().failure.is_some() {
            *ui.result.borrow_mut() = Outcome::Settings;
            let _ = EndDialog(hwnd, 1);
            return 1;
        }
        if id == IDOK.0 || id == LIST && notification == LBN_DBLCLK {
            if ui.composing.get() == 0 {
                if let Some(index) = selected(hwnd).filter(|index| (ui.context.allowed)(*index)) {
                    *ui.result.borrow_mut() = ui.selection(index);
                    let _ = EndDialog(hwnd, 1);
                }
            }
            return 1;
        }
    }
    if msg == WM_CLOSE {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    if msg == WM_ACTIVATE
        && wp.0 & 0xffff == WA_INACTIVE as usize
        && IsWindowVisible(hwnd).as_bool()
    {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    0
}
unsafe extern "system" fn policy(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    std::panic::catch_unwind(|| {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(policy), 1);
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        let ui = &*(data as *const Ui<'_>);
        if blocked(ui, msg) {
            return LRESULT(0);
        }
        if msg == WM_IME_STARTCOMPOSITION {
            ui.composing.set(1);
        }
        if msg == WM_IME_ENDCOMPOSITION {
            ui.composing.set(2);
        }
        if msg == WM_KEYUP || msg == WM_KEYDOWN && lp.0 & (1 << 30) == 0 {
            ui.composing.set(ui.composing.get() & 1);
        }
        if ui.composing.get() == 0 && key(msg, wp) {
            if lp.0 & (1 << 30) == 0 {
                let _ = EndDialog(GetParent(hwnd).unwrap_or_default(), 0);
            }
            return LRESULT(0);
        }
        let control = GetDlgCtrlID(hwnd);
        // There is no visible IDOK. Keep arrows and Enter in the picker instead of
        // letting DialogBox move focus or activate the last focused small button.
        if msg == WM_GETDLGCODE && matches!(control, SEARCH | LIST) && lp.0 != 0 {
            let code = DefSubclassProc(hwnd, msg, wp, lp).0;
            let extra = if wp.0 == VK_RETURN.0 as usize {
                DLGC_WANTMESSAGE
            } else {
                DLGC_WANTARROWS
            };
            return LRESULT(code | extra as isize);
        }
        if matches!(msg, WM_SETFOCUS | WM_KILLFOCUS) && matches!(control, SEARCH | CLEAR) {
            if let Ok(parent) = GetParent(hwnd) {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(parent), None, false);
            }
        }
        if control == SEARCH
            && msg == WM_KEYDOWN
            && ui.composing.get() == 0
            && view::move_selection(hwnd, wp)
        {
            return LRESULT(0);
        }
        if ui.composing.get() == 0
            && msg == WM_KEYDOWN
            && wp.0 == VK_RETURN.0 as usize
            && [SEARCH, LIST].contains(&control)
        {
            if lp.0 & (1 << 30) == 0 {
                SendMessageW(
                    GetParent(hwnd).unwrap_or_default(),
                    WM_COMMAND,
                    Some(WPARAM(IDOK.0 as usize)),
                    None,
                );
            }
            return LRESULT(0);
        }
        if control == LIST {
            view::hover(hwnd, ui, msg, lp);
            let point = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            if msg == WM_LBUTTONDOWN {
                ui.pressed.set(row_at(hwnd, lp).map(|row| (row, point)));
            } else if matches!(msg, WM_CANCELMODE | WM_CAPTURECHANGED) {
                ui.pressed.set(None);
            } else if msg == WM_LBUTTONUP {
                let press = ui.pressed.take();
                let result = DefSubclassProc(hwnd, msg, wp, lp);
                let row = row_at(hwnd, lp);
                let threshold = (4 * GetDpiForWindow(hwnd).max(96) / 96).max(1);
                if ui.composing.get() == 0
                    && press.is_some_and(|(old, start)| {
                        row == Some(old)
                            && start.x.abs_diff(point.x) <= threshold
                            && start.y.abs_diff(point.y) <= threshold
                    })
                {
                    SendMessageW(
                        GetParent(hwnd).unwrap_or_default(),
                        WM_COMMAND,
                        Some(WPARAM(IDOK.0 as usize)),
                        None,
                    );
                }
                return result;
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    })
    .unwrap_or(LRESULT(0))
}
unsafe fn row_at(hwnd: HWND, lp: LPARAM) -> Option<usize> {
    let row = SendMessageW(hwnd, LB_ITEMFROMPOINT, None, Some(lp)).0 as usize;
    if row >> 16 != 0 {
        return None;
    }
    let mut rect = RECT::default();
    let result = SendMessageW(
        hwnd,
        LB_GETITEMRECT,
        Some(WPARAM(row)),
        Some(LPARAM(&mut rect as *mut _ as isize)),
    );
    let point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    (result.0 != LB_ERR as isize && windows::Win32::Graphics::Gdi::PtInRect(&rect, point).as_bool())
        .then_some(row)
}
fn blocked(ui: &Ui<'_>, msg: u32) -> bool {
    desktop::session_end::with_owner(ui.context.session_end, || {
        desktop::session_end::blocks_input(msg)
    })
}
