//! Borderless dark-glass legacy-session coordinate input: empty defaults, bounded length, never infers historical values from current monitors.
use crate::desktop::modal_shell::{self, controls::Style};
use crate::session_placement::Space;
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::*,
        UI::{Controls::DRAWITEMSTRUCT, WindowsAndMessaging::*},
    },
};

const USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;
const CARDS: [[i32; 4]; 1] = [[10, 28, 270, 108]];
const FOOTER_Y: i32 = 142;

struct Input {
    result: Option<Space>,
}

pub(super) unsafe fn show(owner: HWND) -> Option<Space> {
    let mut input = Input { result: None };
    let template = template();
    if DialogBoxIndirectParamW(
        None,
        template.as_ptr().cast(),
        Some(owner),
        Some(procedure),
        LPARAM(&mut input as *mut _ as isize),
    ) == -1
    {
        eprintln!(
            "Session coordinate dialog failed: {}",
            windows::core::Error::from_win32()
        );
    }
    input.result
}

fn parse(x: &str, y: &str, scale: &str) -> Option<Space> {
    if [x, y, scale].iter().any(|text| text.len() > 64) {
        return None;
    }
    crate::session_coordinates::select(
        Some(Space {
            origin: (x.trim().parse().ok()?, y.trim().parse().ok()?),
            scale: scale.trim().parse().ok()?,
        }),
        None,
    )
    .ok()
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(r) = modal_shell::handle_chrome(hwnd, message, wp, lp, &CARDS, Some(FOOTER_Y)) {
        return r;
    }
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), lp.0);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let _ = modal_shell::install(hwnd, &[101, 102, 103], &[], &[IDOK.0, IDCANCEL.0]);
        SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(IDOK.0 as usize)), None);
        for id in [101, 102, 103] {
            if let Ok(edit) = GetDlgItem(Some(hwnd), id) {
                SendMessageW(edit, 0x00C5, Some(WPARAM(64)), Some(LPARAM(0)));
            }
        }
        return 1;
    }
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), 0);
        return 0;
    }
    if message == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let style = if item.CtlID == IDOK.0 as u32 {
            Style::Primary
        } else {
            Style::Ghost
        };
        modal_shell::controls::draw(item, style, modal_shell::BG_FOOTER);
        return 1;
    }
    if message == WM_CLOSE || (message == WM_COMMAND && wp.0 & 0xffff == IDCANCEL.0 as usize) {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    if message != WM_COMMAND || wp.0 & 0xffff != IDOK.0 as usize {
        return 0;
    }
    let input = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *mut Input;
    if input.is_null() {
        return 0;
    }
    let texts: Vec<_> = [101, 102, 103]
        .into_iter()
        .map(|id| {
            let mut buffer = [0u16; 66];
            let count = GetDlgItemTextW(hwnd, id, &mut buffer) as usize;
            String::from_utf16_lossy(&buffer[..count])
        })
        .collect();
    if let Some(space) = parse(&texts[0], &texts[1], &texts[2]) {
        (*input).result = Some(space);
        let _ = EndDialog(hwnd, 1);
    } else {
        let _ = SetDlgItemTextW(
            hwnd,
            104,
            &HSTRING::from(crate::ui_text::text("session-coordinates-invalid")),
        );
    }
    1
}

fn template() -> Vec<u32> {
    let mut data = Vec::<u16>::new();
    let string = |d: &mut Vec<u16>, t: &str| d.extend(t.encode_utf16().chain([0]));
    let dword = |d: &mut Vec<u16>, v: u32| d.extend([v as u16, (v >> 16) as u16]);
    dword(
        &mut data,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    dword(&mut data, 0);
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let edt = WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
    let items = [
        (
            modal_shell::TITLE_ID,
            0x82,
            0x000D,
            0,
            0,
            290,
            24,
            crate::ui_text::text("session-coordinates-title"),
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 264, 4, 20, 16, ""),
        (
            201,
            0x82,
            0,
            18,
            36,
            68,
            13,
            crate::ui_text::text("session-origin-x"),
        ),
        (101, 0x81, edt, 90, 34, 182, 16, ""),
        (
            202,
            0x82,
            0,
            18,
            58,
            68,
            13,
            crate::ui_text::text("session-origin-y"),
        ),
        (102, 0x81, edt, 90, 56, 182, 16, ""),
        (
            203,
            0x82,
            0,
            18,
            80,
            68,
            13,
            crate::ui_text::text("session-scale"),
        ),
        (103, 0x81, edt, 90, 78, 182, 16, ""),
        (
            104,
            0x82,
            0,
            18,
            100,
            254,
            28,
            crate::ui_text::text("session-coordinates-help"),
        ),
        (
            IDCANCEL.0 as u16,
            0x80,
            btn,
            142,
            148,
            66,
            18,
            crate::ui_text::text("common-cancel"),
        ),
        (
            IDOK.0 as u16,
            0x80,
            btn,
            214,
            148,
            66,
            18,
            crate::ui_text::text("common-ok"),
        ),
    ];
    data.extend([items.len() as u16, 0, 0, 290, 172, 0, 0]);
    string(&mut data, crate::ui_text::text("session-coordinates-title"));
    data.push(9);
    string(&mut data, "Microsoft YaHei UI");
    for (id, class, style, x, y, width, height, text) in items {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        dword(&mut data, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dword(&mut data, 0);
        data.extend([x, y, width, height, id, 0xffff, class]);
        string(&mut data, text);
        data.push(0);
    }
    if data.len() % 2 != 0 {
        data.push(0);
    }
    data.chunks_exact(2)
        .map(|pair| u32::from(pair[0]) | (u32::from(pair[1]) << 16))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_fields_are_required_and_bounded() {
        let value = parse(" -1920 ", "-200", "1.5").unwrap();
        assert_eq!(value.origin, (-1920, -200));
        assert_eq!(value.scale, 1.5);
        for fields in [
            ("", "0", "1"),
            ("0", "", "1"),
            ("0", "0", ""),
            ("0.5", "0", "1"),
            ("2147483648", "0", "1"),
            ("0", "0", "NaN"),
            ("0", "0", "0"),
            ("0", "0", "-1"),
            ("0", "0", "1e309"),
        ] {
            assert!(parse(fields.0, fields.1, fields.2).is_none());
        }
        assert!(parse(&"0".repeat(65), "0", "1").is_none());
        assert!(!template().is_empty());
    }
}
