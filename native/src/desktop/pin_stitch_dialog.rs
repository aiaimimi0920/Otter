//! Multi-pin stitch options; direct file selection occurs only after valid numeric input.
use super::*;
use crate::desktop::modal_shell::{self, controls::Style, field::Unit};
use crate::ui_text::text;
use std::path::PathBuf;
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::UI::Controls::{Dialogs::*, DRAWITEMSTRUCT},
};

pub(super) struct Choice {
    pub options: Options,
    pub destination: Option<PathBuf>,
}

const USER: WINDOW_LONG_PTR_INDEX = WINDOW_LONG_PTR_INDEX((2 * size_of::<isize>()) as i32);
const CREATE_PIN: i32 = 1;
const FILE: i32 = 13;
const HIDDEN_PATH: u16 = 9;
const CARDS: [[i32; 4]; 2] = [[10, 29, 268, 43], [10, 78, 268, 61]];
const FOOTER_Y: i32 = 159;

struct Draft {
    layout: Stitch,
    fit: bool,
    count: usize,
    choice: Option<Choice>,
}

fn template() -> Vec<u32> {
    let mut words = Vec::new();
    let dword = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let string = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    let edit = WS_BORDER.0 | ES_AUTOHSCROLL as u32 | WS_TABSTOP.0;
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let controls = [
        (
            modal_shell::TITLE_ID,
            0x82,
            0x000D,
            0,
            0,
            159,
            24,
            text("stitch-title"),
        ),
        (modal_shell::CLOSE_ID, 0x80, btn, 262, 4, 20, 16, ""),
        (23, 0x82, 2, 158, 7, 100, 12, ""),
        (22, 0x82, 0, 17, 34, 250, 12, text("stitch-direction")),
        (3, 0x80, btn, 17, 49, 80, 16, text("stitch-horizontal")),
        (4, 0x80, btn, 103, 49, 80, 16, text("stitch-vertical")),
        (5, 0x80, btn, 189, 49, 81, 16, text("stitch-grid")),
        (24, 0x82, 0, 17, 84, 186, 12, text("stitch-fit-title")),
        (21, 0x82, 0, 17, 98, 212, 12, text("stitch-fit-detail")),
        (6, 0x80, btn, 230, 89, 39, 17, ""),
        (20, 0x82, 0, 17, 119, 124, 12, text("stitch-gap")),
        (
            7,
            0x81,
            edit | ES_NUMBER as u32 | ES_RIGHT as u32,
            193,
            113,
            77,
            20,
            "0",
        ),
        (10, 0x82, 0, 16, 143, 256, 13, ""),
        (HIDDEN_PATH, 0x81, ES_AUTOHSCROLL as u32, 0, 0, 0, 0, ""),
        // Footer
        (2, 0x80, btn, 18, 165, 61, 18, text("common-cancel")),
        (
            FILE as u16,
            0x80,
            btn,
            88,
            165,
            84,
            18,
            text("stitch-export"),
        ),
        (
            CREATE_PIN as u16,
            0x80,
            btn,
            178,
            165,
            98,
            18,
            text("stitch-pin"),
        ),
    ];
    dword(
        &mut words,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32,
    );
    dword(&mut words, 0);
    words.extend([controls.len() as u16, 0, 0, 288, 189, 0, 0]);
    string(&mut words, text("stitch-title"));
    words.push(9);
    string(&mut words, "Microsoft YaHei UI");
    for (id, class, style, x, y, w, h, label) in controls {
        if words.len() % 2 != 0 {
            words.push(0);
        }
        dword(
            &mut words,
            WS_CHILD.0
                | if id == HIDDEN_PATH {
                    style
                } else {
                    WS_VISIBLE.0 | style
                },
        );
        dword(&mut words, 0);
        words.extend([x, y, w, h, id, 0xffff, class]);
        string(&mut words, label);
        words.push(0);
    }
    if words.len() % 2 != 0 {
        words.push(0);
    }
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

unsafe fn browse_png(hwnd: HWND) -> Option<PathBuf> {
    let mut name = vec![0u16; 32768];
    let filter: Vec<u16> = format!("{}\0*.png\0\0", text("file-filter-png"))
        .encode_utf16()
        .collect();
    let def_ext: Vec<u16> = "png\0".encode_utf16().collect();
    let mut opts = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !GetSaveFileNameW(&mut opts).as_bool() {
        return None;
    }
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    (len > 0).then(|| PathBuf::from(String::from_utf16_lossy(&name[..len])))
}

unsafe fn gap(hwnd: HWND) -> Option<u32> {
    field(hwnd, 7)?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| *n <= 64)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(r) = modal_shell::handle_chrome(hwnd, msg, wp, lp, &CARDS, Some(FOOTER_Y)) {
        return r;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, USER, lp.0);
        let d = &mut *(lp.0 as *mut Draft);
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let _ = modal_shell::install(hwnd, &[7], &[], &[CREATE_PIN, 2, 3, 4, 5, 6, FILE]);
        SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(CREATE_PIN as usize)), None);
        let _ = modal_shell::field::set_unit(hwnd, 7, Unit::Px);
        let _ = modal_shell::segments::register(hwnd, &[&[3, 4, 5]]);
        let _ = SetDlgItemTextW(
            hwnd,
            23,
            &HSTRING::from(crate::ui_text::format1(
                "stitch-selection",
                "count",
                d.count as i64,
            )),
        );
        SendDlgItemMessageW(hwnd, 7, 0x00C5, WPARAM(2), LPARAM(0));
        return 1;
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, USER, 0);
        return 0;
    }
    let ptr = GetWindowLongPtrW(hwnd, USER) as *mut Draft;
    if ptr.is_null() {
        return 0;
    }
    let d = &mut *ptr;
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let (style, bg) = match item.CtlID as i32 {
            CREATE_PIN => (Style::Primary, modal_shell::BG_FOOTER),
            FILE | 2 => (Style::Ghost, modal_shell::BG_FOOTER),
            3 => (
                Style::Segment {
                    active: matches!(d.layout, Stitch::Horizontal),
                },
                modal_shell::BG_CARD,
            ),
            4 => (
                Style::Segment {
                    active: matches!(d.layout, Stitch::Vertical),
                },
                modal_shell::BG_CARD,
            ),
            5 => (
                Style::Segment {
                    active: matches!(d.layout, Stitch::Grid),
                },
                modal_shell::BG_CARD,
            ),
            6 => (Style::Switch { on: d.fit }, modal_shell::BG_CARD),
            _ => return 0,
        };
        modal_shell::controls::draw(item, style, bg);
        return 1;
    }
    if msg == WM_CLOSE {
        let _ = EndDialog(hwnd, 0);
        return 1;
    }
    if msg != WM_COMMAND {
        return 0;
    }
    let id = (wp.0 & 0xffff) as i32;
    match id {
        2 => {
            let _ = EndDialog(hwnd, 0);
        }
        3..=5 => {
            d.layout = match id {
                3 => Stitch::Horizontal,
                4 => Stitch::Vertical,
                _ => Stitch::Grid,
            };
            repaint(hwnd);
        }
        6 => {
            d.fit = !d.fit;
            repaint(hwnd);
        }
        CREATE_PIN | FILE => {
            let Some(gap) = gap(hwnd) else {
                let _ = SetDlgItemTextW(hwnd, 10, &HSTRING::from(text("stitch-invalid")));
                return 1;
            };
            let destination = if id == FILE {
                let preset = field(hwnd, HIDDEN_PATH as i32)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from);
                let Some(path) = preset.or_else(|| browse_png(hwnd)) else {
                    return 1;
                };
                if !path.is_absolute()
                    || !export::codec::Format::Png.accepts(&path)
                    || !path.parent().is_some_and(|p| p.is_dir())
                {
                    let _ = SetDlgItemTextW(hwnd, 10, &HSTRING::from(text("stitch-invalid")));
                    return 1;
                }
                Some(path)
            } else {
                None
            };
            d.choice = Some(Choice {
                options: Options {
                    layout: d.layout,
                    fit: d.fit,
                    gap,
                },
                destination,
            });
            let _ = EndDialog(hwnd, 1);
        }
        _ => return 0,
    }
    1
}

unsafe fn repaint(hwnd: HWND) {
    modal_shell::present_atomic(hwnd);
}

pub(super) unsafe fn choose(hwnd: HWND, count: usize) -> Result<Option<Choice>> {
    let mut draft = Draft {
        layout: Stitch::Horizontal,
        fit: false,
        count,
        choice: None,
    };
    let layout = template();
    if DialogBoxIndirectParamW(
        None,
        layout.as_ptr().cast(),
        Some(hwnd),
        Some(proc),
        LPARAM(&mut draft as *mut _ as isize),
    ) == -1
    {
        return Err(Error::from_win32());
    }
    Ok(draft.choice)
}
