//! A receiver must see the complete text on an excluded surface before copying.
use super::*;
use crate::desktop::modal_shell::{self as shell, controls::Style};
use windows::Win32::{
    Graphics::Gdi::{SetTextColor, HDC},
    UI::{Controls::DRAWITEMSTRUCT, Input::KeyboardAndMouse::SetFocus},
};

fn template() -> Vec<u32> {
    let mut w = Vec::new();
    let d = |v: &mut Vec<u16>, x: u32| v.extend([x as u16, (x >> 16) as u16]);
    let string = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    d(
        &mut w,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32 | DS_CENTER as u32,
    );
    d(&mut w, 0);
    w.extend([6, 0, 0, 192, 118, 0, 0]);
    string(&mut w, tr("app-card-copy"));
    w.push(9);
    string(&mut w, "Microsoft YaHei UI");
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    for (id, class, style, x, y, width, height, label) in [
        (
            shell::TITLE_ID,
            0x82,
            0x000D,
            0,
            0,
            172,
            20,
            tr("app-card-copy"),
        ),
        (shell::CLOSE_ID, 0x80, btn, 172, 2, 18, 16, ""),
        (
            3,
            0x81,
            WS_BORDER.0
                | WS_VSCROLL.0
                | WS_TABSTOP.0
                | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            8,
            25,
            176,
            50,
            "",
        ),
        (4, 0x82, 0, 8, 78, 176, 11, tr("card-remote-note")),
        (2, 0x80, btn, 92, 98, 44, 15, tr("common-cancel")),
        (1, 0x80, btn, 140, 98, 44, 15, tr("card-copy-now")),
    ] {
        if w.len() % 2 != 0 {
            w.push(0)
        }
        d(&mut w, WS_VISIBLE.0 | WS_CHILD.0 | style);
        d(&mut w, 0);
        w.extend([x, y, width, height, id, 0xffff, class]);
        string(&mut w, label);
        w.push(0);
    }
    if w.len() % 2 != 0 {
        w.push(0)
    }
    w.chunks_exact(2)
        .map(|s| s[0] as u32 | ((s[1] as u32) << 16))
        .collect()
}
unsafe fn init(h: HWND, lp: LPARAM) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let mut a = 0;
    GetWindowDisplayAffinity(h, &mut a)?;
    if a != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(stale());
    }
    shell::install(h, &[3], &[], &[1, 2, shell::CLOSE_ID as i32])?;
    let value = &*(lp.0 as *const HSTRING);
    SetDlgItemTextW(h, 3, value)?;
    if GetWindowTextLengthW(GetDlgItem(Some(h), 3)?) as usize != value.len() {
        return Err(stale());
    }
    SendMessageW(h, DM_SETDEFID, Some(WPARAM(2)), None);
    let _ = SetFocus(Some(GetDlgItem(Some(h), 2)?));
    Ok(())
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        if init(h, lp).is_err() {
            let _ = EndDialog(h, -2);
        }
        return 0;
    }
    if let Some(r) = shell::handle_chrome(h, msg, wp, lp, &[], Some(93)) {
        if msg == WM_CTLCOLORSTATIC && GetDlgCtrlID(HWND(lp.0 as *mut _)) == 4 {
            SetTextColor(HDC(wp.0 as *mut _), shell::bgr(shell::text_muted()));
        }
        return r;
    }
    match msg {
        WM_DRAWITEM if lp.0 != 0 => {
            let item = &*(lp.0 as *const DRAWITEMSTRUCT);
            shell::controls::draw(
                item,
                if item.CtlID == 1 {
                    Style::Primary
                } else {
                    Style::Ghost
                },
                shell::BG_FOOTER,
            );
        }
        WM_CLOSE => {
            let _ = EndDialog(h, 2);
        }
        WM_COMMAND if matches!(wp.0 & 0xffff, 1 | 2) => {
            let _ = EndDialog(h, (wp.0 & 0xffff) as isize);
        }
        _ => return 0,
    }
    1
}
pub(super) unsafe fn show(owner: HWND, text: &str) -> Result<bool> {
    let value = HSTRING::from(crate::desktop::modal_message::normalize_newlines(text));
    let words = template();
    match DialogBoxIndirectParamW(
        None,
        words.as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&value as *const _ as isize),
    ) {
        1 => Ok(true),
        2 => Ok(false),
        _ => Err(stale()),
    }
}
