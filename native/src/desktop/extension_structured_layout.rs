//! Protected borderless dark right-angle dialog controls and logical selection summary.
use super::*;
use crate::desktop::modal_shell::{self, controls::Style};
use windows::Win32::{System::SystemServices::SS_OWNERDRAW, UI::Controls::DRAWITEMSTRUCT};

const CARDS_DLU: [[i32; 4]; 1] = [[5, 28, 340, 152]];
const FOOTER_DLU_Y: i32 = 222;

pub(super) fn template() -> Vec<u32> {
    let mut v = Vec::new();
    let word = |v: &mut Vec<u16>, x: u32| v.extend([x as u16, (x >> 16) as u16]);
    let string = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    word(
        &mut v,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    word(&mut v, 0);
    v.extend([17 + grid::PAGE as u16, 0, 0, 350, 248, 0, 0]);
    string(&mut v, text("ocr-structured-title"));
    v.push(9);
    string(&mut v, "Segoe UI");
    let mut item = |id, class, style, x, y, w, h, label: &str| {
        if v.len() % 2 != 0 {
            v.push(0)
        }
        word(&mut v, WS_CHILD.0 | WS_VISIBLE.0 | style);
        word(&mut v, 0);
        v.extend([x, y, w, h, id, 0xffff, class]);
        string(&mut v, label);
        v.push(0);
    };
    const SS_NOPREFIX: u32 = 0x80; // WinUser.h: render '&' literally.
    let od_btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    item(
        modal_shell::TITLE_ID,
        0x82,
        SS_OWNERDRAW.0,
        0,
        0,
        350,
        24,
        "",
    );
    item(
        modal_shell::CLOSE_ID,
        0x80,
        BS_OWNERDRAW as u32,
        326,
        3,
        20,
        18,
        "",
    );
    item(31, 0x82, SS_NOPREFIX, 9, 32, 331, 12, "");
    item(32, 0x82, SS_NOPREFIX, 7, 46, 335, 110, "");
    for slot in 0..grid::PAGE {
        item(40 + slot as u16, 0x80, od_btn, 7, 46, 55, 16, "");
    }
    item(33, 0x82, 0x100, 7, 63, 335, 93, "");
    item(34, 0x82, SS_NOPREFIX, 9, 158, 331, 20, "");
    for (id, x, w, key) in [
        (21, 6, 78, "ocr-grid-rows"),
        (22, 88, 78, "ocr-grid-cols"),
        (23, 170, 78, "ocr-grid-all"),
        (24, 170, 90, "ocr-formula-copy"),
        (25, 252, 91, "ocr-grid-extend"),
    ] {
        item(id, 0x80, od_btn, x, 184, w, 16, text(key));
    }
    for (i, label) in [
        "ocr-structured-txt",
        "ocr-structured-csv",
        "ocr-structured-tsv",
        "ocr-structured-md",
    ]
    .into_iter()
    .enumerate()
    {
        item(
            10 + i as u16,
            0x80,
            od_btn,
            6 + 85 * i as u16,
            203,
            82,
            16,
            text(label),
        );
    }
    item(
        20,
        0x80,
        od_btn,
        6,
        227,
        100,
        16,
        text("ocr-structured-next"),
    );
    item(2, 0x80, od_btn, 255, 227, 88, 16, text("common-cancel"));
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}

pub(super) unsafe fn install_theme(h: HWND) -> Result<()> {
    let mut buttons = vec![2, 10, 11, 12, 13, 20, 21, 22, 23, 24, 25];
    for slot in 0..grid::PAGE {
        buttons.push(40 + slot as i32);
    }
    modal_shell::install(h, &[], &[], &buttons)
}

pub(super) unsafe fn handle_theme(
    h: HWND,
    d: &Dialog<'_>,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<isize> {
    if let Some(handled) =
        modal_shell::handle_chrome(h, msg, wp, lp, &CARDS_DLU, Some(FOOTER_DLU_Y))
    {
        return Some(handled);
    }
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        let id = item.CtlID as usize;
        let (style, bg) = if (10..=13).contains(&id) || id == 24 {
            (Style::Primary, modal_shell::bg_modal())
        } else if (40..40 + grid::PAGE).contains(&id) {
            let sheet = d.sheet.get();
            let col = sheet.offset[1] + id - 40;
            let active = sheet
                .range
                .is_some_and(|[_, l, _, e]| l == col && e == col + 1);
            (Style::Pill { active }, modal_shell::BG_CARD)
        } else if id == 2 || id == 20 {
            (Style::Ghost, modal_shell::BG_FOOTER)
        } else {
            (Style::Ghost, modal_shell::bg_modal())
        };
        modal_shell::controls::draw(item, style, bg);
        return Some(1);
    }
    None
}

unsafe fn repaint_child_bg(h: HWND, id: i32) {
    if let Ok(ctl) = GetDlgItem(Some(h), id) {
        let mut r = RECT::default();
        if GetWindowRect(ctl, &mut r).is_ok() {
            let _ = windows::Win32::Graphics::Gdi::MapWindowPoints(
                None,
                Some(h),
                std::slice::from_raw_parts_mut((&mut r as *mut RECT).cast::<POINT>(), 2),
            );
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), Some(&r), true);
        }
    }
}

pub(super) unsafe fn refresh(h: HWND, d: &Dialog<'_>) -> Result<()> {
    let i = d.index.get();
    let b = &d.blocks[i];
    SetDlgItemTextW(
        h,
        31,
        &HSTRING::from(crate::ui_text::format(
            "ocr-structured-page",
            &[
                ("index", ((i + 1) as i64).into()),
                ("count", (d.blocks.len() as i64).into()),
            ],
        )),
    )?;
    repaint_child_bg(h, 31);
    let table = matches!(b, Block::Table(_));
    let offset = d.sheet.get().offset[1];
    let visible = match b {
        Block::Table(g) => (g.size().1 - offset).min(grid::PAGE),
        _ => 0,
    };
    for slot in 0..grid::PAGE {
        let id = 40 + slot as i32;
        let button = GetDlgItem(Some(h), id)?;
        // Do not carry a pressed button across page changes.
        SendMessageW(button, WM_CANCELMODE, None, None);
        if slot < visible {
            let edge = |i| 7 + (335 * i / visible) as i32;
            let mut r = RECT {
                left: edge(slot),
                top: 46,
                right: edge(slot + 1),
                bottom: 62,
            };
            MapDialogRect(h, &mut r)?;
            SetWindowPos(
                button,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            )?;
            SetDlgItemTextW(
                h,
                id,
                &HSTRING::from(crate::ui_text::format(
                    "ocr-grid-column",
                    &[("column", ((offset + slot + 1) as i64).into())],
                )),
            )?;
        } else {
            let _ = ShowWindow(button, SW_HIDE);
        }
    }
    for (id, visible) in [
        (32, !table),
        (33, table),
        (21, table),
        (22, table),
        (23, table),
        (25, table),
        (24, matches!(b, Block::Formula(_))),
    ] {
        let _ = ShowWindow(
            GetDlgItem(Some(h), id)?,
            if visible { SW_SHOWNA } else { SW_HIDE },
        );
    }
    SetDlgItemTextW(
        h,
        32,
        &HSTRING::from(match b {
            Block::Formula(s) | Block::Plain(s) => s.as_str(),
            _ => "",
        }),
    )?;
    repaint_child_bg(h, 32);
    let _ =
        windows::Win32::Graphics::Gdi::InvalidateRect(Some(GetDlgItem(Some(h), 33)?), None, false);
    let _ = EnableWindow(GetDlgItem(Some(h), 20)?, d.blocks.len() > 1);
    status(h, d)
}

pub(super) unsafe fn status(h: HWND, d: &Dialog<'_>) -> Result<()> {
    let s = d.sheet.get();
    let table = matches!(d.blocks[d.index.get()], Block::Table(_));
    let _ = EnableWindow(GetDlgItem(Some(h), 25)?, table && s.start_cell().is_some());
    for cmd in 10..=13 {
        let _ = EnableWindow(GetDlgItem(Some(h), cmd)?, s.ready() && (table || cmd == 10));
    }
    for slot in 0..grid::PAGE {
        if let Ok(btn) = GetDlgItem(Some(h), 40 + slot as i32) {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(btn), None, false);
        }
    }
    let label = if let Block::Table(g) = &d.blocks[d.index.get()] {
        let (rows, cols) = g.size();
        let [r, c] = s.offset;
        let span =
            |r: usize, c: usize, b: usize, e: usize| format!("{}–{} × {}–{}", r + 1, b, c + 1, e);
        let page = span(r, c, (r + grid::PAGE).min(rows), (c + grid::PAGE).min(cols));
        let selection = if let Some([row, col]) = s.corner {
            crate::ui_text::format(
                "ocr-grid-opposite",
                &[
                    ("row", ((row + 1) as i64).into()),
                    ("column", ((col + 1) as i64).into()),
                ],
            )
            .to_string()
        } else if !s.ready() {
            text("ocr-grid-incomplete").to_owned()
        } else if let Some([r, c, b, e]) = s.range {
            span(r, c, b, e)
        } else {
            text("ocr-grid-all").to_owned()
        };
        crate::ui_text::format(
            "ocr-grid-status",
            &[
                ("page", page.as_str().into()),
                ("selection", selection.as_str().into()),
            ],
        )
        .to_string()
    } else if matches!(d.blocks[d.index.get()], Block::Plain(_)) {
        text("ocr-grid-text-fallback").to_owned()
    } else {
        String::new()
    };
    SetDlgItemTextW(h, 34, &HSTRING::from(label))?;
    repaint_child_bg(h, 34);
    Ok(())
}
