//! Native search over the already loaded favorite index. Filtered rows map
//! to original slots; no preview/image worker is used.
use super::index::Entry;
use otter_core::library_search_filter::Query;
use windows::{
    core::{w, Error, Result, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::{EM_SETCUEBANNER, EM_SETLIMITTEXT},
            WindowsAndMessaging::*,
        },
    },
};
const EDIT: i32 = 410;
#[path = "favorite_result_list.rs"]
mod results;
use results::Picker;
use windows::Win32::UI::Controls::{
    LVN_GETDISPINFOW, LVS_NOCOLUMNHEADER, LVS_OWNERDATA, LVS_REPORT, LVS_SINGLESEL, NMHDR,
    NMLVDISPINFOW, NM_DBLCLK,
};
const LIST: i32 = 411;
#[cfg(test)]
#[path = "favorite_full_profile_tests.rs"]
pub(super) mod full_profile;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
pub(super) fn select(owner: HWND, entries: &[Entry]) -> Result<Option<usize>> {
    let picker = Picker::new(entries);
    // A zero-child DLGTEMPLATE; create standard system controls after the font
    // and client rectangle are known. DWORD storage guarantees native alignment.
    let template = [
        WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | DS_MODALFRAME as u32,
        0,
        0,
        280 << 16,
        180,
        0,
        0,
    ];
    // DLGTEMPLATE words: cdit, x, y, cx, cy followed by menu/class/title zeros.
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
    SetWindowTextW(
        h,
        &HSTRING::from(crate::ui_text::text("library-search-favorites")),
    )?;
    let mut r = RECT::default();
    GetClientRect(h, &mut r)?;
    let scale = |x: i32| x * windows::Win32::UI::HiDpi::GetDpiForWindow(h).max(96) as i32 / 96;
    let create = |class: PCWSTR,
                  label: &str,
                  id: i32,
                  style: u32,
                  x: i32,
                  y: i32,
                  width: i32,
                  height: i32|
     -> Result<HWND> {
        let control = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            &HSTRING::from(label),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style),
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
    let edit = create(
        w!("EDIT"),
        "",
        EDIT,
        WS_BORDER.0 | ES_AUTOHSCROLL as u32,
        scale(8),
        scale(8),
        r.right - scale(16),
        scale(24),
    )?;
    SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(256)), None);
    let label = HSTRING::from(crate::ui_text::text("library-search-label"));
    SendMessageW(
        edit,
        EM_SETCUEBANNER,
        Some(WPARAM(1)),
        Some(LPARAM(label.as_ptr() as isize)),
    );
    results::init()?;
    let list = create(
        w!("SysListView32"),
        "",
        LIST,
        WS_BORDER.0
            | WS_VSCROLL.0
            | LVS_REPORT
            | LVS_OWNERDATA
            | LVS_SINGLESEL
            | LVS_NOCOLUMNHEADER,
        scale(8),
        scale(40),
        r.right - scale(16),
        r.bottom - scale(82),
    )?;
    results::column(list, (r.right - scale(40)).max(1))?;
    create(
        w!("BUTTON"),
        crate::ui_text::text("library-copy-pin"),
        IDOK.0,
        BS_DEFPUSHBUTTON as u32,
        scale(8),
        r.bottom - scale(34),
        scale(96),
        scale(26),
    )?;
    create(
        w!("BUTTON"),
        crate::ui_text::text("common-cancel"),
        IDCANCEL.0,
        0,
        scale(112),
        r.bottom - scale(34),
        scale(96),
        scale(26),
    )?;
    Ok(())
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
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
