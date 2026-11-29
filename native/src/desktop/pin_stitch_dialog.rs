//! Configure one stitch operation. No document handles or pixels enter the modal.
use super::*;
use crate::ui_text::text;
use std::path::PathBuf;

pub(super) struct Choice {
    pub options: Options,
    pub destination: Option<PathBuf>,
}
const USER: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX((2 * size_of::<isize>()) as i32);
const FILE: usize = 13;

fn template() -> Vec<u32> {
    let mut words = Vec::new();
    let dword = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let string = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    let edit = WS_BORDER.0 | ES_AUTOHSCROLL as u32 | WS_TABSTOP.0;
    let button = WS_TABSTOP.0;
    let controls = [
        (
            3,
            0x80,
            button | BS_AUTORADIOBUTTON as u32 | WS_GROUP.0,
            8,
            6,
            86,
            16,
            text("pin-stitch-horizontal"),
        ),
        (
            4,
            0x80,
            button | BS_AUTORADIOBUTTON as u32,
            96,
            6,
            86,
            16,
            text("pin-stitch-vertical"),
        ),
        (
            5,
            0x80,
            button | BS_AUTORADIOBUTTON as u32,
            184,
            6,
            90,
            16,
            text("pin-stitch-grid"),
        ),
        (
            6,
            0x80,
            button | BS_AUTOCHECKBOX as u32 | WS_GROUP.0,
            8,
            26,
            264,
            16,
            text("stitch-fit"),
        ),
        (20, 0x82, 0, 8, 49, 142, 13, text("stitch-gap")),
        (7, 0x81, edit | ES_NUMBER as u32, 154, 46, 116, 16, "0"),
        (21, 0x82, 0, 8, 71, 142, 13, text("stitch-color")),
        (8, 0x81, edit, 154, 68, 116, 16, "#FFFFFF"),
        (22, 0x82, 0, 8, 91, 264, 14, text("stitch-file-label")),
        (9, 0x81, edit, 8, 107, 262, 18, ""),
        (10, 0x82, 0, 8, 129, 262, 20, ""),
        (
            1,
            0x80,
            button | BS_DEFPUSHBUTTON as u32,
            8,
            153,
            84,
            18,
            text("stitch-pin"),
        ),
        (
            FILE as u16,
            0x80,
            button,
            97,
            153,
            84,
            18,
            text("stitch-export"),
        ),
        (2, 0x80, button, 186, 153, 84, 18, text("common-cancel")),
    ];
    dword(
        &mut words,
        WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | DS_SETFONT as u32 | DS_MODALFRAME as u32,
    );
    dword(&mut words, 0);
    words.extend([controls.len() as u16, 0, 0, 278, 179, 0, 0]);
    string(&mut words, text("stitch-configure"));
    words.push(9);
    string(&mut words, "Microsoft YaHei UI");
    for (id, class, style, x, y, w, h, label) in controls {
        if words.len() % 2 != 0 {
            words.push(0)
        }
        dword(&mut words, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dword(&mut words, 0);
        words.extend([x, y, w, h, id, 0xffff, class]);
        string(&mut words, label);
        words.push(0);
    }
    words.push(0);
    words
        .chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}

unsafe fn field(hwnd: HWND, id: i32) -> Option<String> {
    let mut buf = [0u16; 4098];
    let n = GetDlgItemTextW(hwnd, id, &mut buf) as usize;
    (n < 4097)
        .then(|| String::from_utf16(&buf[..n]).ok())
        .flatten()
}
unsafe fn read(hwnd: HWND, file: bool) -> Option<Choice> {
    let checked = |id| SendDlgItemMessageW(hwnd, id, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1;
    let layout = if checked(3) {
        Stitch::Horizontal
    } else if checked(4) {
        Stitch::Vertical
    } else if checked(5) {
        Stitch::Grid
    } else {
        return None;
    };
    let gap = field(hwnd, 7)?.parse::<u32>().ok().filter(|n| *n <= 64)?;
    let color = field(hwnd, 8)?;
    let hex = color.strip_prefix('#').unwrap_or(&color);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = u32::from_str_radix(hex, 16).ok()?;
    let destination = if file {
        let path = PathBuf::from(field(hwnd, 9)?.trim());
        if !path.is_absolute()
            || !export::codec::Format::Png.accepts(&path)
            || !path.parent()?.is_dir()
        {
            return None;
        }
        Some(path)
    } else {
        None
    };
    Some(Choice {
        options: Options {
            layout,
            fit: checked(6),
            gap,
            background: [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8],
        },
        destination,
    })
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            SetWindowLongPtrW(hwnd, USER, lp.0);
            SendDlgItemMessageW(hwnd, 3, BM_SETCHECK, WPARAM(1), LPARAM(0));
        }
        WM_CLOSE => {
            let _ = EndDialog(hwnd, 0);
        }
        WM_COMMAND => match wp.0 & 0xffff {
            2 => {
                let _ = EndDialog(hwnd, 0);
            }
            id @ (1 | FILE) => {
                if let Some(c) = read(hwnd, id == FILE) {
                    *(GetWindowLongPtrW(hwnd, USER) as *mut Option<Choice>) = Some(c);
                    let _ = EndDialog(hwnd, 1);
                } else {
                    let _ = SetDlgItemTextW(hwnd, 10, &HSTRING::from(text("stitch-invalid")));
                }
            }
            _ => return 0,
        },
        _ => return 0,
    }
    1
}
pub(super) unsafe fn choose(hwnd: HWND) -> Result<Option<Choice>> {
    let mut choice = None;
    let layout = template();
    if DialogBoxIndirectParamW(
        None,
        layout.as_ptr().cast(),
        Some(hwnd),
        Some(proc),
        LPARAM(&mut choice as *mut _ as isize),
    ) == -1
    {
        return Err(Error::from_win32());
    }
    Ok(choice)
}
