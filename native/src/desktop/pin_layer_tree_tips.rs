//! Three non-overlapping tooltip tools share the tree HWND. Keep text alive
//! until after the tooltip is destroyed, including while changing language.
use super::{paint, TreeHost};
use crate::ui_text::{self, DisplayLanguage};
use windows::core::{w, Error, Result, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, RECT};
use windows::Win32::UI::Controls::{
    TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetClientRect, GetWindow, GetWindowLongW, SendMessageW,
    GWL_EXSTYLE, GW_OWNER, WINDOW_EX_STYLE, WINDOW_STYLE, WS_EX_TOPMOST, WS_POPUP,
};

pub(super) struct Tips {
    popup: HWND,
    root: HWND,
    bounds: [RECT; 3],
    language: DisplayLanguage,
    labels: [HSTRING; 3],
}

impl Drop for Tips {
    fn drop(&mut self) {
        unsafe {
            if GetWindow(self.popup, GW_OWNER).ok() == Some(self.root) {
                let _ = DestroyWindow(self.popup);
            }
        }
    }
}

pub(super) unsafe fn sync(root: HWND, tree: HWND, host: &TreeHost, dpi: u32) -> Result<()> {
    let mut cr = RECT::default();
    GetClientRect(tree, &mut cr)?;
    let bounds = paint::compute_layout(cr, dpi).buttons;
    let language = ui_text::current_language();
    if host
        .tips
        .borrow()
        .as_ref()
        .is_some_and(|t| t.bounds == bounds && t.language == language)
    {
        return Ok(());
    }
    let ex = if GetWindowLongW(root, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
        WS_EX_TOPMOST
    } else {
        WINDOW_EX_STYLE::default()
    };
    let popup = CreateWindowExW(
        ex,
        TOOLTIPS_CLASSW,
        w!(""),
        WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
        0,
        0,
        0,
        0,
        Some(root),
        None,
        None,
        None,
    )?;
    let tips = Tips {
        popup,
        root,
        bounds,
        language,
        labels: [
            "pin-layer-new-tip",
            "pin-layer-menu-merge",
            "pin-layer-delete-tip",
        ]
        .map(|key| HSTRING::from(ui_text::text(key))),
    };
    for (i, label) in tips.labels.iter().enumerate() {
        let info = TTTOOLINFOW {
            cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: tree,
            uId: i + 1,
            rect: bounds[i],
            lpszText: PWSTR(label.as_ptr() as *mut _),
            ..Default::default()
        };
        if SendMessageW(
            popup,
            TTM_ADDTOOLW,
            None,
            Some(LPARAM(&info as *const _ as isize)),
        )
        .0 == 0
        {
            return Err(Error::new(E_FAIL, "Cannot register layer action tooltip"));
        }
    }
    drop(host.tips.replace(Some(tips)));
    Ok(())
}
