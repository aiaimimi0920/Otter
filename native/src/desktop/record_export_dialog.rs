//! Post-stop, local-only format consent. An unprotected dialog cannot return
//! a choice. The subsequent folder grant is independent of these buttons.
use super::{
    codec::{Choice, Format},
    *,
};
use std::cell::Cell;
use windows::Win32::{System::SystemServices::SS_OWNERDRAW, UI::Controls::DRAWITEMSTRUCT};
const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const FORMATS: [(u16, Format, &str); 3] = [
    (20, Format::Webp, "Animated WebP"),
    (21, Format::Gif, "GIF"),
    (22, Format::Mp4, "MP4 (H.264)"),
];
struct State {
    preview: preview::Preview,
    ready: Cell<bool>,
    choice: Cell<Option<Choice>>,
    error: Cell<Option<Error>>,
}
impl State {
    fn new(preview: preview::Preview) -> Self {
        Self {
            preview,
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
    v.extend([10, 0, 0, 260, 188, 0, 0]);
    text(&mut v, ui_text::text("record-export-title"));
    v.push(9);
    text(&mut v, "Segoe UI");
    let button = WS_TABSTOP.0;
    let edit = WS_TABSTOP.0 | WS_BORDER.0 | ES_NUMBER as u32;
    for (id, x, y, w, h, class, style, label) in [
        (30, 5, 4, 250, 65, 0x82, SS_OWNERDRAW.0, ""),
        (
            31,
            5,
            76,
            60,
            14,
            0x82,
            0,
            ui_text::text("record-trim-start"),
        ),
        (32, 66, 73, 51, 16, 0x81, edit, "0"),
        (
            33,
            130,
            76,
            60,
            14,
            0x82,
            0,
            ui_text::text("record-trim-end"),
        ),
        (34, 193, 73, 62, 16, 0x81, edit, ""),
        (35, 5, 94, 250, 36, 0x82, 0, ""),
        (20, 5, 133, 78, 19, 0x80, button, FORMATS[0].2),
        (21, 89, 133, 78, 19, 0x80, button, FORMATS[1].2),
        (22, 173, 133, 82, 19, 0x80, button, FORMATS[2].2),
        (
            2,
            173,
            160,
            82,
            19,
            0x80,
            button,
            ui_text::text("common-cancel"),
        ),
    ] {
        if v.len() % 2 != 0 {
            v.push(0)
        }
        dw(&mut v, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dw(&mut v, 0);
        v.extend([x, y, w, h, id, 0xffff, class]);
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
unsafe fn value(h: HWND, id: i32) -> Option<u32> {
    let mut buf = [0u16; 8];
    let n = GetDlgItemTextW(h, id, &mut buf) as usize;
    if !(1..=6).contains(&n) {
        return None;
    }
    buf[..n].iter().try_fold(0u32, |v, &c| {
        (48..=57)
            .contains(&c)
            .then(|| v.checked_mul(10)?.checked_add(u32::from(c - 48)))
            .flatten()
    })
}
unsafe fn range(h: HWND, s: &State) -> Option<[u32; 2]> {
    let (a, b) = (value(h, 32)?, value(h, 34)?);
    (a < b && b <= s.preview.duration).then_some([a, b])
}
unsafe fn update(h: HWND, s: &State) {
    let text = match range(h, s) {
        Some([a, b]) => ui_text::format(
            "record-trim-info",
            &[
                ("selected", (b - a).to_string().into()),
                ("total", s.preview.duration.to_string().into()),
                ("bytes", s.preview.bytes.to_string().into()),
                // Only an estimate for the lossless source, never a prediction
                // of GIF/H.264 size or a substitute for the sink quota.
                (
                    "estimate",
                    (s.preview.bytes * u64::from(b - a))
                        .div_ceil(u64::from(s.preview.duration))
                        .to_string()
                        .into(),
                ),
            ],
        ),
        None => ui_text::text("record-trim-invalid").to_string(),
    };
    let _ = SetDlgItemTextW(h, 35, &HSTRING::from(text));
    if let Ok(panel) = GetDlgItem(Some(h), 30) {
        let _ = InvalidateRect(Some(panel), None, false);
    }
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
                Ok(()) => {
                    if s.preview.audio {
                        for id in [20, 21] {
                            if let Ok(button) = GetDlgItem(Some(h), id) {
                                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                                    button, false,
                                );
                            }
                        }
                    }
                    s.ready.set(true);
                    let _ = SetDlgItemTextW(h, 34, &HSTRING::from(s.preview.duration.to_string()));
                    update(h, s);
                }
                Err(e) => {
                    s.error.set(Some(e));
                    let _ = EndDialog(h, 0);
                }
            }
            1
        }
        WM_COMMAND if s.ready.get() => {
            let id = (wp.0 & 0xffff) as u16;
            let notify = (wp.0 >> 16) as u32;
            if let Some((_, format, _)) = FORMATS.iter().find(|f| f.0 == id) {
                if notify != BN_CLICKED
                    || !GetDlgItem(Some(h), i32::from(id)).is_ok_and(|b| b.0 as isize == lp.0)
                {
                    return 0;
                }
                if let Err(e) = hints::protected(h) {
                    s.choice.set(None);
                    s.error.set(Some(e));
                    let _ = EndDialog(h, 0);
                    return 1;
                }
                if s.preview.audio && *format != Format::Mp4 {
                    return 1;
                }
                let Some(span) = range(h, s) else { return 1 };
                let mut choice = Choice::full(*format);
                if span != [0, s.preview.duration] {
                    choice.range = Some(span);
                }
                s.choice.set(Some(choice));
                let _ = EndDialog(h, 1);
                1
            } else if matches!(id, 32 | 34) && notify == EN_CHANGE {
                update(h, s);
                1
            } else if id == 2
                && notify == BN_CLICKED
                && (lp.0 == 0 || GetDlgItem(Some(h), 2).is_ok_and(|b| b.0 as isize == lp.0))
            {
                s.choice.set(None);
                let _ = EndDialog(h, 0);
                1
            } else {
                0
            }
        }
        WM_DRAWITEM if wp.0 == 30 && s.ready.get() => {
            if let Some(item) = (lp.0 as *const DRAWITEMSTRUCT).as_ref() {
                capture_input::thumbnail_display::paint(
                    item,
                    range(h, s).map(|span| s.preview.at(span[0])),
                );
            }
            1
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
pub(super) unsafe fn choose(owner: HWND, preview: preview::Preview) -> Result<Option<Choice>> {
    let s = State::new(preview);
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
