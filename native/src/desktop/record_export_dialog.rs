//! Post-stop, local-only format consent. An unprotected dialog cannot return
//! a choice. The subsequent folder grant is independent of these buttons.
use super::{
    codec::{Choice, Format},
    *,
};
use std::cell::Cell;
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const FORMATS: [(u16, Format, &str); 3] = [
    (20, Format::Webp, "Animated WebP"),
    (21, Format::Gif, "GIF"),
    (22, Format::Mp4, "MP4 (H.264)"),
];
struct State {
    ready: Cell<bool>,
    choice: Cell<Option<Choice>>,
    error: Cell<Option<Error>>,
}
impl State {
    fn new() -> Self {
        Self {
            ready: Cell::new(false),
            choice: Cell::new(None),
            error: Cell::new(None),
        }
    }
}
fn template() -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let text = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    dw(
        &mut v,
        WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    dw(&mut v, 0);
    v.extend([4, 0, 0, 230, 58, 0, 0]);
    text(&mut v, ui_text::text("record-export-title"));
    v.push(9);
    text(&mut v, "Segoe UI");
    for (id, x, y, w, label) in [
        (20, 5, 5, 70, FORMATS[0].2),
        (21, 80, 5, 70, FORMATS[1].2),
        (22, 155, 5, 70, FORMATS[2].2),
        (2, 155, 33, 70, ui_text::text("common-cancel")),
    ] {
        if v.len() % 2 != 0 {
            v.push(0)
        }
        dw(&mut v, WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0);
        dw(&mut v, 0);
        v.extend([x, y, w, 19, id, 0xffff, 0x80]);
        text(&mut v, label);
        v.push(0);
    }
    if v.len() % 2 != 0 {
        v.push(0);
    }
    v.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}
unsafe fn protect(h: HWND) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    Ok(())
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const State).as_ref() else {
        return 0;
    };
    match msg {
        WM_INITDIALOG => {
            match protect(h) {
                Ok(()) => s.ready.set(true),
                Err(e) => {
                    s.error.set(Some(e));
                    let _ = EndDialog(h, 0);
                }
            }
            1
        }
        WM_COMMAND if s.ready.get() => {
            let id = wp.0 as u16;
            if let Some((_, format, _)) = FORMATS.iter().find(|f| f.0 == id) {
                s.choice.set(Some(Choice::full(*format)));
                let _ = EndDialog(h, 1);
                1
            } else if id == 2 {
                s.choice.set(None);
                let _ = EndDialog(h, 0);
                1
            } else {
                0
            }
        }
        WM_CLOSE => {
            s.choice.set(None);
            let _ = EndDialog(h, 0);
            1
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(h, USER, 0);
            0
        }
        _ => 0,
    }
}
pub(super) unsafe fn choose(owner: HWND) -> Result<Option<Choice>> {
    let s = State::new();
    let code = DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&s as *const _ as isize),
    );
    if code == -1 {
        return Err(Error::from_win32());
    }
    if let Some(e) = s.error.take() {
        return Err(e);
    }
    Ok(s.choice.get().filter(|_| code == 1))
}
#[cfg(test)]
#[path = "record_export_tests.rs"]
mod tests;
