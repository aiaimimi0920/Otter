//! Borderless dark-glass search over the already loaded favorite index.
//! Filtered rows map to original slots; no preview/image worker is used.
use super::index::Entry;
use crate::desktop::modal_shell::{self, controls::Style};
use otter_core::library_search_filter::Query;
use windows::{
    core::{w, Error, Result, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::{
                SetWindowTheme, DRAWITEMSTRUCT, EM_SETCUEBANNER, EM_SETLIMITTEXT, LVN_GETDISPINFOW,
                LVS_NOCOLUMNHEADER, LVS_OWNERDATA, LVS_REPORT, LVS_SINGLESEL, NMHDR,
                NMLVCUSTOMDRAW, NMLVDISPINFOW, NM_CUSTOMDRAW, NM_DBLCLK,
            },
            WindowsAndMessaging::*,
        },
    },
};

const EDIT: i32 = 410;
const LIST: i32 = 411;
#[path = "favorite_result_list.rs"]
mod results;
use results::Picker;
#[cfg(test)]
#[path = "favorite_full_profile_tests.rs"]
pub(super) mod full_profile;

const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);

pub(super) fn select(owner: HWND, entries: &[Entry]) -> Result<Option<usize>> {
    let picker = Picker::new(entries);
    // Borderless zero-child DLGTEMPLATE; create system controls dynamically after client bounds resolve.
    let template = [
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_MODALFRAME as u32,
        0,
        0,
        300 << 16,
        210,
        0,
        0,
    ];
    let result = unsafe {
        DialogBoxIndirectParamW(
            None,
            template.as_ptr().cast(),
            Some(owner),
            Some(proc),
            LPARAM(&picker as *const _ as isize),
        )
    };
    match result {
        -1 => Err(Error::from_win32()),
        -2 => Err(Error::new(
            E_FAIL,
            crate::ui_text::text("library-unavailable-data-preserved"),
        )),
        0 => Ok(None),
        n if n > 0 && n as usize <= entries.len() => Ok(Some(n as usize - 1)),
        _ => Err(Error::new(E_UNEXPECTED, "Invalid search selection")),
    }
}

unsafe fn controls(h: HWND) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let title = crate::ui_text::text("library-search-favorites");
    SetWindowTextW(h, &HSTRING::from(title))?;
    let mut r = RECT::default();
    GetClientRect(h, &mut r)?;
    let scale = |x: i32| x * windows::Win32::UI::HiDpi::GetDpiForWindow(h).max(96) as i32 / 96;
    let create = |class: PCWSTR,
                  label: &str,
                  id: i32,
                  style: u32,
                  tabstop: bool,
                  x: i32,
                  y: i32,
                  width: i32,
                  height: i32|
     -> Result<HWND> {
        let ws = WS_CHILD
            | WS_VISIBLE
            | if tabstop {
                WS_TABSTOP
            } else {
                WINDOW_STYLE::default()
            }
            | WINDOW_STYLE(style);
        let control = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            &HSTRING::from(label),
            ws,
            x,
            y,
            width,
            height,
            Some(h),
            Some(HMENU(id as isize as *mut _)),
            None,
            None,
        )?;
        SendMessageW(
            control,
            WM_SETFONT,
            Some(WPARAM(GetStockObject(DEFAULT_GUI_FONT).0 as usize)),
            None,
        );
        Ok(control)
    };

    let hdr_h = scale(34);
    create(
        w!("STATIC"),
        title,
        modal_shell::TITLE_ID as i32,
        0x000D,
        false,
        0,
        0,
        r.right,
        hdr_h,
    )?;
    create(
        w!("BUTTON"),
        "",
        modal_shell::CLOSE_ID as i32,
        BS_OWNERDRAW as u32,
        true,
        (r.right - scale(30)).max(0),
        scale(5),
        scale(24),
        scale(24),
    )?;

    let edit = create(
        w!("EDIT"),
        "",
        EDIT,
        WS_BORDER.0 | ES_AUTOHSCROLL as u32,
        true,
        scale(10),
        hdr_h + scale(8),
        (r.right - scale(20)).max(16),
        scale(26),
    )?;
    SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(256)), None);
    let cue = HSTRING::from(crate::ui_text::text("library-search-label"));
    SendMessageW(
        edit,
        EM_SETCUEBANNER,
        Some(WPARAM(1)),
        Some(LPARAM(cue.as_ptr() as isize)),
    );

    results::init()?;
    let list_top = hdr_h + scale(42);
    let footer_h = scale(42);
    let list_h = (r.bottom - list_top - footer_h - scale(8)).max(24);
    let list = create(
        w!("SysListView32"),
        "",
        LIST,
        WS_VSCROLL.0 | LVS_REPORT | LVS_OWNERDATA | LVS_SINGLESEL | LVS_NOCOLUMNHEADER,
        true,
        scale(11),
        list_top + 1,
        (r.right - scale(22)).max(16),
        list_h,
    )?;
    let _ = SetWindowTheme(list, w!("DarkMode_Explorer"), None);
    let bg_col = LPARAM(modal_shell::bgr(modal_shell::bg_field()).0 as isize);
    let fg_col = LPARAM(modal_shell::bgr(modal_shell::text_main()).0 as isize);
    SendMessageW(list, 0x1001, None, Some(bg_col)); // LVM_SETBKCOLOR
    SendMessageW(list, 0x1026, None, Some(bg_col)); // LVM_SETTEXTBKCOLOR
    SendMessageW(list, 0x1024, None, Some(fg_col)); // LVM_SETTEXTCOLOR
    SendMessageW(list, 0x1036, Some(WPARAM(0x10020)), Some(LPARAM(0x10020))); // FULLROWSELECT | DOUBLEBUFFER
    results::column(list, (r.right - scale(44)).max(1))?;

    let btn_y = (r.bottom - scale(33)).max(0);
    create(
        w!("BUTTON"),
        crate::ui_text::text("common-cancel"),
        IDCANCEL.0,
        BS_OWNERDRAW as u32,
        true,
        (r.right - scale(206)).max(8),
        btn_y,
        scale(94),
        scale(26),
    )?;
    create(
        w!("BUTTON"),
        crate::ui_text::text("library-copy-pin"),
        IDOK.0,
        BS_OWNERDRAW as u32,
        true,
        (r.right - scale(104)).max(8),
        btn_y,
        scale(94),
        scale(26),
    )?;
    modal_shell::install(h, &[EDIT], &[], &[IDOK.0, IDCANCEL.0])?;
    SendMessageW(h, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
    Ok(())
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_ERASEBKGND && wp.0 != 0 {
        let dc = HDC(wp.0 as *mut _);
        modal_shell::paint_surface(h, dc, &[], None);
        let mut rc = RECT::default();
        if GetClientRect(h, &mut rc).is_ok() {
            let scale = |x: i32| modal_shell::px(h, x);
            let footer_top = (rc.bottom - scale(42)).max(0);
            modal_shell::aa::fill(
                dc,
                RECT {
                    top: footer_top,
                    ..rc
                },
                modal_shell::BG_FOOTER,
            );
            modal_shell::aa::fill(
                dc,
                RECT {
                    top: footer_top,
                    bottom: footer_top + 1,
                    ..rc
                },
                modal_shell::BORDER_CARD,
            );
            if let Ok(list) = GetDlgItem(Some(h), LIST) {
                let mut lr = RECT::default();
                if GetWindowRect(list, &mut lr).is_ok() {
                    let _ = MapWindowPoints(
                        None,
                        Some(h),
                        std::slice::from_raw_parts_mut((&mut lr as *mut RECT).cast::<POINT>(), 2),
                    );
                    let frame = RECT {
                        left: lr.left - 1,
                        top: lr.top - 1,
                        right: lr.right + 1,
                        bottom: lr.bottom + 1,
                    };
                    modal_shell::aa::rounded(
                        dc,
                        frame,
                        0,
                        modal_shell::bg_field(),
                        modal_shell::BORDER_FIELD,
                    );
                }
            }
            let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
            let old = SetDCBrushColor(dc, modal_shell::bgr(modal_shell::BORDER_OUTER));
            FrameRect(dc, &rc, brush);
            SetDCBrushColor(dc, old);
        }
        return 1;
    }
    if let Some(r) = modal_shell::handle_chrome(h, msg, wp, lp, &[], None) {
        return r;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
        if controls(h)
            .and_then(|()| (*(lp.0 as *const Picker)).refresh(h))
            .is_err()
        {
            let _ = EndDialog(h, -2);
        }
        return 1;
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(h, USER, 0);
        return 0;
    }
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let style = if item.CtlID == IDOK.0 as u32 {
            Style::Primary
        } else {
            Style::Ghost
        };
        modal_shell::controls::draw(item, style, modal_shell::BG_FOOTER);
        return 1;
    }
    let Some(p) = (GetWindowLongPtrW(h, USER) as *const Picker).as_ref() else {
        return 0;
    };
    let id = (wp.0 & 0xffff) as i32;
    let notify = wp.0 >> 16;
    if msg == WM_CLOSE || (msg == WM_COMMAND && id == IDCANCEL.0) {
        let _ = EndDialog(h, 0);
        return 1;
    }
    let mut activate = false;
    if msg == WM_NOTIFY && lp.0 != 0 {
        let header = &*(lp.0 as *const NMHDR);
        if header.idFrom == LIST as usize && GetDlgItem(Some(h), LIST).ok() == Some(header.hwndFrom)
        {
            if header.code == LVN_GETDISPINFOW {
                p.display(&mut *(lp.0 as *mut NMLVDISPINFOW));
                return 1;
            }
            if header.code == NM_CUSTOMDRAW {
                let out = p.custom_draw(header.hwndFrom, &mut *(lp.0 as *mut NMLVCUSTOMDRAW));
                SetWindowLongPtrW(h, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), out);
                return 1;
            }
            activate = header.code == NM_DBLCLK
                && (*(lp.0 as *const windows::Win32::UI::Controls::NMITEMACTIVATE)).iItem >= 0;
        }
    }
    if msg != WM_COMMAND && !activate {
        return 0;
    }
    if id == EDIT && notify == EN_CHANGE as usize {
        if p.refresh(h).is_err() {
            let _ = EndDialog(h, -2);
        }
        return 1;
    }
    if id == IDOK.0 || activate {
        if let Some(slot) = p.selected(h) {
            let _ = EndDialog(h, slot as isize + 1);
        }
        return 1;
    }
    0
}
