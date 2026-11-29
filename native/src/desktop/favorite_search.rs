//! Native search over the already loaded favorite index. List item data is
//! the original index, not the filtered row. No preview/image worker is used.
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
const LIST: i32 = 411;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
struct Picker<'a> {
    entries: &'a [Entry],
}
pub(super) fn select(owner: HWND, entries: &[Entry]) -> Result<Option<usize>> {
    let picker = Picker { entries };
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
    create(
        w!("LISTBOX"),
        "",
        LIST,
        WS_BORDER.0 | WS_VSCROLL.0 | LBS_NOTIFY as u32,
        scale(8),
        scale(40),
        r.right - scale(16),
        r.bottom - scale(82),
    )?;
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
unsafe fn refresh(h: HWND, entries: &[Entry]) -> Result<()> {
    let mut text = [0u16; 257];
    let len = GetDlgItemTextW(h, EDIT, &mut text) as usize;
    let q = Query::new(&String::from_utf16_lossy(&text[..len]));
    let list = GetDlgItem(Some(h), LIST)?;
    let _hold = neuro_mini_ui::paint_batch::Hold::new(list);
    SendMessageW(list, LB_RESETCONTENT, None, None);
    for (slot, entry) in entries.iter().enumerate() {
        if !entry.keywords.matches(&q) {
            continue;
        }
        let label = HSTRING::from(&entry.label);
        let row = SendMessageW(
            list,
            LB_ADDSTRING,
            None,
            Some(LPARAM(label.as_ptr() as isize)),
        )
        .0;
        if row < 0
            || SendMessageW(
                list,
                LB_SETITEMDATA,
                Some(WPARAM(row as usize)),
                Some(LPARAM(slot as isize)),
            )
            .0 < 0
        {
            return Err(Error::new(E_OUTOFMEMORY, "Favorite result capacity"));
        }
    }
    SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), None);
    Ok(())
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
        if controls(h)
            .and_then(|()| refresh(h, (*(lp.0 as *const Picker)).entries))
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
    if msg != WM_COMMAND {
        return 0;
    }
    if id == EDIT && notify == EN_CHANGE as usize {
        if refresh(h, p.entries).is_err() {
            let _ = EndDialog(h, -2);
        }
        return 1;
    }
    if id == IDOK.0 || (id == LIST && notify == LBN_DBLCLK as usize) {
        if let Ok(list) = GetDlgItem(Some(h), LIST) {
            let row = SendMessageW(list, LB_GETCURSEL, None, None).0;
            if row >= 0 {
                let slot = SendMessageW(list, LB_GETITEMDATA, Some(WPARAM(row as usize)), None).0;
                if slot >= 0 && (slot as usize) < p.entries.len() {
                    let _ = EndDialog(h, slot + 1);
                }
            }
        }
        return 1;
    }
    0
}
