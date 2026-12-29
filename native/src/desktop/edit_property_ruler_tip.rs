//! The number EDIT already has a tooltip, but the ruler is drawn on its parent.
//! Register that hit rectangle on the same themed tooltip, not a second popup.
use super::*;
use crate::ui_text::{self, DisplayLanguage};
use windows::{
    core::{Error, HSTRING, PWSTR},
    Win32::{
        System::Threading::GetCurrentThreadId,
        UI::Controls::{
            TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_DELTOOLW, TTM_NEWTOOLRECTW,
            TTM_UPDATETIPTEXTW, TTTOOLINFOW,
        },
    },
};

pub(in crate::desktop) const TOOL: usize = 0x4f54_5354;

// Only scan on the first projection of a new STEP edit. Match the exact owner
// on this UI thread; unrelated app tooltips never receive our text or messages.
pub(in crate::desktop) unsafe fn tooltip(root: HWND) -> Option<HWND> {
    unsafe extern "system" fn find(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
        let pair = &mut *(data.0 as *mut (HWND, HWND));
        if GetWindow(hwnd, GW_OWNER).ok() == Some(pair.0) {
            let mut class = [0u16; 32];
            let n = GetClassNameW(hwnd, &mut class) as usize;
            if &class[..n] == TOOLTIPS_CLASSW.as_wide() {
                pair.1 = hwnd;
                return false.into();
            }
        }
        true.into()
    }
    let mut pair = (root, HWND::default());
    let _ = EnumThreadWindows(
        GetCurrentThreadId(),
        Some(find),
        LPARAM(&mut pair as *mut _ as _),
    );
    (!pair.1.is_invalid()).then_some(pair.1)
}

struct Tip {
    popup: HWND,
    root: HWND,
    language: DisplayLanguage,
    text: HSTRING,
}
impl Tip {
    unsafe fn info(&self, edit: HWND) -> TTTOOLINFOW {
        // A Number's value starts 22 DIP after the field origin and 4 DIP down.
        let mut p = POINT::default();
        MapWindowPoints(Some(edit), Some(self.root), std::slice::from_mut(&mut p));
        let dpi = GetDpiForWindow(self.root).max(96) as i32;
        let px = |v: i32| (v * dpi + 48) / 96;
        TTTOOLINFOW {
            cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: self.root,
            uId: TOOL,
            rect: RECT {
                left: p.x - px(22),
                top: p.y - px(4),
                right: p.x,
                bottom: p.y + px(24),
            },
            lpszText: PWSTR(self.text.as_ptr() as *mut _),
            ..Default::default()
        }
    }
}

unsafe fn send(popup: HWND, message: u32, info: TTTOOLINFOW) -> LRESULT {
    SendMessageW(
        popup,
        message,
        None,
        Some(LPARAM(&info as *const _ as isize)),
    )
}

pub(super) unsafe fn sync(root: HWND) -> Result<()> {
    let Ok(edit) = GetDlgItem(Some(root), i32::from(super::super::STEP) * 4) else {
        return Ok(());
    };
    let language = ui_text::current_language();
    let mut ptr = 0;
    if GetWindowSubclass(edit, Some(watch), TOOL, Some(&mut ptr)).as_bool() {
        let tip = &mut *(ptr as *mut Tip);
        if tip.language != language {
            tip.language = language;
            let old = std::mem::replace(&mut tip.text, HSTRING::from(ui_text::text("edit-step")));
            send(tip.popup, TTM_UPDATETIPTEXTW, tip.info(edit));
            drop(old);
        }
        return Ok(());
    }
    let popup = tooltip(root).ok_or_else(|| Error::new(E_HANDLE, "Missing property tooltip"))?;
    let tip = Box::new(Tip {
        popup,
        root,
        language,
        text: HSTRING::from(ui_text::text("edit-step")),
    });
    if send(popup, TTM_ADDTOOLW, tip.info(edit)).0 == 0 {
        return Err(Error::new(
            E_FAIL,
            "Could not register size increment tooltip",
        ));
    }
    if let Err(e) = SetWindowSubclass(edit, Some(watch), TOOL, &*tip as *const _ as usize).ok() {
        send(popup, TTM_DELTOOLW, tip.info(edit));
        return Err(e);
    }
    let _ = Box::into_raw(tip);
    Ok(())
}

unsafe extern "system" fn watch(
    edit: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(edit, Some(watch), id);
        let tip = Box::from_raw(data as *mut Tip);
        if GetWindow(tip.popup, GW_OWNER).ok() == Some(tip.root) {
            send(tip.popup, TTM_DELTOOLW, tip.info(edit));
        }
    } else if msg == WM_WINDOWPOSCHANGED {
        let tip = &*(data as *const Tip);
        send(tip.popup, TTM_NEWTOOLRECTW, tip.info(edit));
    }
    DefSubclassProc(edit, msg, wp, lp)
}
