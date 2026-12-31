//! Native dialog geometry is in DLUs. The two interactive owner-draw
//! surfaces pass hit testing to the dialog, which owns mouse capture.
use super::{modal_shell, text, HWND, LPARAM, LRESULT, WPARAM};
use windows::core::Result;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, BS_OWNERDRAW, DS_CENTER, DS_SETFONT, ES_AUTOHSCROLL, ES_NUMBER, HTTRANSPARENT,
    IDCANCEL, WM_NCDESTROY, WM_NCHITTEST, WS_BORDER, WS_CHILD, WS_CLIPCHILDREN, WS_POPUP,
    WS_TABSTOP, WS_VISIBLE,
};

pub(super) const ROWS: usize = 5;
pub(super) const CARDS: [[i32; 4]; 2] = [[8, 28, 268, 210], [282, 28, 174, 210]];
pub(super) const FOOTER: i32 = 257;
pub(super) const PREVIEW: u16 = 100;
pub(super) const LIST: u16 = 101;
pub(super) const STATUS: u16 = 102;
pub(super) const RADIUS: u16 = 103;
pub(super) const COLOR: u16 = 104;
pub(super) const NAME: u16 = 105;
pub(super) const OPACITY: u16 = 106;
pub(super) const MOVE: u16 = 110;
pub(super) const BRUSH: u16 = 111;
pub(super) const ERASE: u16 = 112;
pub(super) const BOX: u16 = 113;
pub(super) const LASSO: u16 = 114;
pub(super) const MASK: u16 = 115;
pub(super) const COPY: u16 = 116;
pub(super) const CLEAR: u16 = 117;
pub(super) const PREVIOUS: u16 = 120;
pub(super) const NEXT: u16 = 121;
pub(super) const VISIBLE: u16 = 122;
pub(super) const LOCK: u16 = 123;
pub(super) const RENAME: u16 = 124;
pub(super) const FADE: u16 = 125;
pub(super) const RAISE: u16 = 126;
pub(super) const LOWER: u16 = 127;
pub(super) const ROTATE: u16 = 128;
pub(super) const GROW: u16 = 129;
pub(super) const SHRINK: u16 = 130;
pub(super) const DUPLICATE: u16 = 131;
pub(super) const MERGE: u16 = 132;
pub(super) const DELETE: u16 = 133;
pub(super) const UNDO: u16 = 140;
pub(super) const REDO: u16 = 141;
pub(super) const NEW: u16 = 142;
pub(super) const IMPORT: u16 = 143;
pub(super) const PASTE: u16 = 144;
pub(super) const AI: u16 = 145;

type Button = (u16, [u16; 4], &'static str);
fn buttons() -> [Button; 29] {
    [
        (MOVE, [14, 34, 40, 17], text("pin-layers-move")),
        (BRUSH, [57, 34, 40, 17], text("pin-layers-brush")),
        (ERASE, [100, 34, 40, 17], text("pin-layers-erase")),
        (BOX, [143, 34, 40, 17], text("pin-layers-box")),
        (LASSO, [186, 34, 40, 17], text("pin-layers-lasso")),
        (MASK, [229, 34, 41, 17], text("pin-layers-mask")),
        (COPY, [143, 215, 83, 17], text("pin-layers-from-area")),
        (CLEAR, [229, 215, 41, 17], text("pin-layers-clear")),
        (PREVIOUS, [395, 33, 25, 16], "‹"),
        (NEXT, [424, 33, 25, 16], "›"),
        (VISIBLE, [288, 136, 46, 16], text("pin-layers-visible")),
        (LOCK, [337, 136, 46, 16], text("pin-layers-lock")),
        (RAISE, [386, 136, 30, 16], "↑"),
        (LOWER, [419, 136, 30, 16], "↓"),
        (RENAME, [395, 156, 54, 17], text("pin-layers-rename")),
        (FADE, [395, 176, 54, 17], text("common-apply")),
        (ROTATE, [288, 196, 50, 16], "↻ 90°"),
        (SHRINK, [341, 196, 51, 16], "80 %"),
        (GROW, [395, 196, 54, 16], "125 %"),
        (DUPLICATE, [288, 216, 50, 16], text("pin-layers-duplicate")),
        (MERGE, [341, 216, 56, 16], text("pin-layers-merge")),
        (DELETE, [400, 216, 49, 16], text("common-delete")),
        (UNDO, [9, 263, 44, 18], text("common-undo")),
        (REDO, [56, 263, 44, 18], text("common-redo")),
        (NEW, [111, 263, 59, 18], text("pin-layers-new")),
        (PASTE, [173, 263, 44, 18], text("common-paste")),
        (IMPORT, [220, 263, 69, 18], text("pin-layers-import")),
        (AI, [302, 263, 88, 18], text("pin-layers-ai")),
        (IDCANCEL.0 as u16, [395, 263, 60, 18], text("common-close")),
    ]
}

pub(super) fn template() -> Vec<u32> {
    fn dword(buf: &mut Vec<u16>, value: u32) {
        buf.extend([value as u16, (value >> 16) as u16]);
    }
    fn wide(buf: &mut Vec<u16>, value: &str) {
        buf.extend(value.encode_utf16().chain([0]));
    }
    let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let field = WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32;
    let heading = text("pin-layers-title");
    let items = [
        (modal_shell::TITLE_ID, 0x82, 13, [0, 0, 464, 24], heading),
        (modal_shell::CLOSE_ID, 0x80, btn, [439, 4, 20, 16], ""),
        (PREVIEW, 0x82, 13, [14, 55, 256, 156], ""),
        (LIST, 0x82, 13, [288, 52, 161, 80], ""),
        (STATUS, 0x82, 0, [11, 242, 441, 13], text("pin-layers-tip")),
        (150, 0x82, 0, [14, 218, 37, 13], text("pin-layers-radius")),
        (
            RADIUS,
            0x81,
            field | ES_NUMBER as u32,
            [52, 215, 25, 17],
            "",
        ),
        (151, 0x82, 0, [81, 218, 8, 13], "#"),
        (COLOR, 0x81, field, [90, 215, 49, 17], ""),
        (152, 0x82, 0, [288, 36, 104, 13], text("pin-layers-list")),
        (NAME, 0x81, field, [288, 156, 104, 17], ""),
        (153, 0x82, 0, [288, 179, 65, 13], text("pin-layers-opacity")),
        (
            OPACITY,
            0x81,
            field | ES_NUMBER as u32,
            [354, 176, 38, 17],
            "",
        ),
    ];
    let mut buf = vec![];
    let buttons = buttons();
    dword(
        &mut buf,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | (DS_SETFONT | DS_CENTER) as u32,
    );
    dword(&mut buf, 0);
    buf.extend([(items.len() + buttons.len()) as u16, 0, 0, 464, 287, 0, 0]);
    wide(&mut buf, heading);
    buf.push(9);
    wide(&mut buf, "Microsoft YaHei UI");
    for (id, class, style, rect, caption) in items.into_iter().chain(
        buttons
            .into_iter()
            .map(|(id, rect, label)| (id, 0x80, btn, rect, label)),
    ) {
        buf.resize(buf.len().next_multiple_of(2), 0);
        dword(&mut buf, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dword(&mut buf, 0);
        buf.extend(rect);
        buf.extend([id, 0xffff, class]);
        wide(&mut buf, caption);
        buf.push(0);
    }
    buf.resize(buf.len().next_multiple_of(2), 0);
    buf.chunks_exact(2)
        .map(|pair| u32::from(pair[0]) | u32::from(pair[1]) << 16)
        .collect()
}

pub(super) unsafe fn install(h: HWND) -> Result<()> {
    let edits = [NAME, OPACITY, RADIUS, COLOR].map(i32::from);
    let buttons = buttons().map(|(id, ..)| i32::from(id));
    crate::desktop::strip_theme::modeless::attach(h)?;
    modal_shell::install(h, &edits, &[], &buttons)?;
    for id in [PREVIEW, LIST] {
        let surface = GetDlgItem(Some(h), id.into())?;
        SetWindowSubclass(surface, Some(surface_proc), 1, 0).ok()?;
    }
    Ok(())
}

unsafe extern "system" fn surface_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(surface_proc), id);
    }
    DefSubclassProc(h, msg, wp, lp)
}
