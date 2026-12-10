//! Native translation EDIT owns its window, font, and brush; composition defers edit shortcuts to the IME.
use super::translation_export_bake::Theme;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::{
    core::{w, Error, Result, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::EM_SETLIMITTEXT, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
            Shell::*, WindowsAndMessaging::*,
        },
    },
};

const DONE: u32 = WM_APP + 0x5E0;
const CANCEL: u32 = WM_APP + 0x5E1;
const BLUR: u32 = WM_APP + 0x5E2;
pub(super) const LIMIT: usize = 2 * otter_core::translation_block_layout::MAX_TEXT_CHARS;
static EPOCH: AtomicUsize = AtomicUsize::new(4);

pub(super) struct Window {
    hwnd: HWND,
    epoch: usize,
    paper: COLORREF,
    ink: COLORREF,
    brush: HBRUSH,
    font: HFONT,
}

fn color([r, g, b]: [u8; 3]) -> COLORREF {
    COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16))
}

impl Window {
    pub(super) unsafe fn new(
        hwnd: HWND,
        bounds: [f32; 4],
        height: f32,
        mode: (bool, bool),
        text: &str,
        theme: Theme,
    ) -> Result<Self> {
        let dpi = GetDpiForWindow(hwnd).max(1) as f32 / 96.;
        let [l, t, r, b] = bounds.map(|n| (n * dpi).round() as i32);
        let flags = if mode.1 {
            ES_AUTOHSCROLL
        } else {
            ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN
        };
        let epoch = EPOCH
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(4))
            .map_err(|_| Error::from(E_FAIL))?;
        let input = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            &HSTRING::from(text.replace('\n', "\r\n")),
            WS_CHILD
                | WS_TABSTOP
                | WINDOW_STYLE((flags | if mode.0 { ES_CENTER } else { 0 }) as u32),
            l,
            t,
            (r - l).max(1),
            (b - t).max(1),
            Some(hwnd),
            None,
            None,
            None,
        )?;
        let paper = color(theme.paper);
        let edit = Self {
            hwnd: input,
            epoch,
            paper,
            ink: color(theme.ink),
            brush: CreateSolidBrush(paper),
            font: CreateFontW(
                -(height * dpi).round().max(1.) as i32,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            ),
        };
        if edit.font.is_invalid()
            || edit.brush.is_invalid()
            || !SetWindowSubclass(
                input,
                Some(key),
                DONE as usize,
                epoch | (usize::from(mode.1) << 1),
            )
            .as_bool()
        {
            return Err(Error::from_win32());
        }
        SendMessageW(
            input,
            WM_SETFONT,
            Some(WPARAM(edit.font.0 as usize)),
            Some(LPARAM(1)),
        );
        SendMessageW(input, EM_SETLIMITTEXT, Some(WPARAM(LIMIT)), None);
        Ok(edit)
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(super) unsafe fn notify(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<Notice> {
        if self.hwnd.0 as isize != lp.0 {
            return None;
        }
        if matches!(msg, WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC) {
            let dc = HDC(wp.0 as *mut _);
            SetBkColor(dc, self.paper);
            SetTextColor(dc, self.ink);
            return Some(Notice::Color(LRESULT(self.brush.0 as isize)));
        }
        (matches!(msg, DONE | CANCEL | BLUR) && wp.0 == self.epoch).then_some(Notice::Finish {
            commit: msg != CANCEL,
            blur: msg == BLUR,
        })
    }
}

pub(super) enum Notice {
    Color(LRESULT),
    Finish { commit: bool, blur: bool },
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(HGDIOBJ(self.font.0));
            let _ = DeleteObject(HGDIOBJ(self.brush.0));
        }
    }
}

unsafe extern "system" fn key(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    flags: usize,
) -> LRESULT {
    if super::session_end::blocks_input(msg) {
        return LRESULT(0);
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(key), DONE as usize);
    } else if msg == WM_IME_STARTCOMPOSITION {
        let _ = SetWindowSubclass(hwnd, Some(key), DONE as usize, flags | 1);
    }
    if flags & 1 == 0
        && matches!(msg, WM_KEYDOWN | WM_CHAR | WM_KEYUP)
        && (wp.0 == VK_ESCAPE.0 as usize || flags & 2 != 0 && wp.0 == VK_RETURN.0 as usize)
    {
        if msg == WM_KEYDOWN && lp.0 & (1 << 30) == 0 {
            post(
                hwnd,
                flags,
                if wp.0 == VK_ESCAPE.0 as usize {
                    CANCEL
                } else {
                    DONE
                },
            );
        }
        return LRESULT(0);
    }
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if msg == WM_IME_ENDCOMPOSITION && IsWindow(Some(hwnd)).as_bool() {
        let _ = SetWindowSubclass(hwnd, Some(key), DONE as usize, flags & !1);
    }
    if msg == WM_KILLFOCUS {
        post(hwnd, flags, BLUR);
    }
    result
}

unsafe fn post(hwnd: HWND, flags: usize, msg: u32) {
    if let Ok(parent) = GetParent(hwnd) {
        if let Err(error) = PostMessageW(
            Some(parent),
            msg,
            WPARAM(flags & !3),
            LPARAM(hwnd.0 as isize),
        ) {
            eprintln!("native-translation-edit-post: {error}");
        }
    }
}
