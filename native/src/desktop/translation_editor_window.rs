//! Native EDIT owns input/IME; the shared DirectWrite view paints the exact committed layout.
use super::{
    text_input::inline::boxed::{Fixed, View},
    translation_export_bake::{Rendered, Theme},
    translation_layer_paint::raster::repair::Repair,
    translation_overrides::valid_text,
};
#[path = "translation_editor_popup.rs"]
mod popup;
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
pub(super) use popup::show;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use windows::core::{w, Error, Result, HSTRING};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::UI::Controls::{
    EM_GETIMESTATUS, EM_GETMODIFY, EM_SETIMESTATUS, EM_SETLIMITTEXT,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};

pub(super) const DONE: u32 = WM_APP + 0x5E0;
const CANCEL: u32 = WM_APP + 0x5E1;
const BLUR: u32 = WM_APP + 0x5E2;
const LIMIT: usize = 2 * otter_core::translation_block_layout::MAX_TEXT_CHARS;
static EPOCH: AtomicUsize = AtomicUsize::new(2);

pub(super) struct Window {
    popup: popup::Window,
    hwnd: HWND,
    epoch: usize,
    pub(super) repair: std::rc::Rc<Repair>,
    pub(super) view: std::rc::Rc<View>,
}

impl Window {
    pub(super) unsafe fn new(
        hwnd: HWND,
        mut bounds: [f32; 4],
        scale: [f32; 2],
        lines: usize,
        item: Arc<Rendered>,
        theme: Theme,
    ) -> Result<Self> {
        let epoch = EPOCH
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(2))
            .map_err(|_| Error::from(E_FAIL))?;
        bounds[2] += item.glyphs.spare_width() as f32 * scale[0];
        // Reserve only the verified blank paper. DirectWrite can then wrap a
        // draft without resizing the native EDIT (which would break IME input).
        bounds[3] += item.glyphs.spare_height() as f32 * scale[1];
        let (popup, dpi) = popup::Window::new(hwnd, bounds, theme)?;
        let mut client = RECT::default();
        GetClientRect(popup.hwnd(), &mut client)?;
        let initial = item
            .text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\n', "\r\n");
        let input = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            &HSTRING::from(initial),
            // These flags allow the hidden GDI layout to accept text beyond
            // its client area. Only the fixed DirectWrite cover is painted.
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_CLIPCHILDREN
                | WINDOW_STYLE(
                    (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL | ES_AUTOHSCROLL) as u32,
                ),
            0,
            0,
            client.right,
            client.bottom,
            Some(popup.hwnd()),
            None,
            None,
            None,
        )?;
        let scale = scale.map(|s| s * dpi);
        let pin_pixel = popup.origin();
        let inset = item.glyphs.inset();
        let origin = [
            inset + (bounds[0] * dpi - pin_pixel.x as f32) / scale[0],
            inset + (bounds[1] * dpi - pin_pixel.y as f32) / scale[1],
        ];
        let repair = std::rc::Rc::new(Repair::new(input));
        let cached = repair.clone();
        let view = View::install_fixed(
            input,
            Fixed {
                scale,
                origin,
                ink: popup::color(theme.ink),
                paper: popup::color(theme.paper),
                reflow: Box::new(move |hwnd, previous, repair_tick| {
                    if repair_tick {
                        // An unfinished tick must not read the text, lay out glyphs
                        // or repaint the draft. Only the EDIT timer consumes the job.
                        let finished = cached.poll();
                        if matches!(finished, Ok(false)) {
                            return Ok(None);
                        }
                        // On worker failure the normal commit path can retry exactly;
                        // never bake the temporary paper or discard a pending Enter.
                        if let Some(msg) = cached.notice.take() {
                            post(hwnd, epoch, msg);
                        }
                        finished?;
                    }
                    let (units, crlf) = read(hwnd)?;
                    if !repair_tick {
                        if previous.is_some_and(|(p, lf)| p.has_units(&units) && lf == crlf) {
                            return Ok(None);
                        }
                        cached.notice.set(None);
                    }
                    let (layout, preview) = item.glyphs.draft_frame(lines, units, &cached)?;
                    Ok(Some((layout, crlf, preview)))
                }),
            },
        )?;
        if !SetWindowSubclass(input, Some(key), DONE as usize, epoch).as_bool() {
            return Err(Error::from_win32());
        }
        SendMessageW(input, EM_SETLIMITTEXT, Some(WPARAM(LIMIT)), None);
        let selector = Some(WPARAM(EMSIS_COMPOSITIONSTRING as usize));
        let ime = SendMessageW(input, EM_GETIMESTATUS, selector, None);
        SendMessageW(
            input,
            EM_SETIMESTATUS,
            selector,
            Some(LPARAM(ime.0 | EIMES_COMPLETECOMPSTRKILLFOCUS as isize)),
        );
        Ok(Self {
            popup,
            hwnd: input,
            epoch,
            repair,
            view,
        })
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(super) unsafe fn enable_ocr_selection(&self) -> Result<()> {
        SetWindowSubclass(self.hwnd, Some(ocr_pointer), self.epoch, NO_PRESS).ok()
    }

    pub(super) fn placement(&self) -> (HWND, POINT) {
        (self.popup.hwnd(), self.popup.origin())
    }

    pub(super) fn value(&self) -> Result<String> {
        let (units, _) = read(self.hwnd)?;
        let text = String::from_utf16(&units).map_err(|_| Error::from(E_INVALIDARG))?;
        valid_text(&text)
            .then_some(text)
            .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid translation edit"))
    }

    pub(super) fn notify(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<Notice> {
        if !matches!(msg, DONE | CANCEL | BLUR)
            || wp.0 != self.epoch
            || self.hwnd.0 as isize != lp.0
        {
            return None;
        }
        if msg != CANCEL && self.repair.pending() {
            if self.repair.notice.get() != Some(DONE) {
                self.repair.notice.set(Some(msg));
            }
            return None;
        }
        Some(Notice {
            commit: msg != CANCEL,
            blur: msg == BLUR,
        })
    }
}

// Only click-opened OCR rows use this subclass. A translated paragraph or a
// changed draft keeps the native EDIT's selection, undo, IME and context menu.
const NO_PRESS: usize = usize::MAX;

unsafe extern "system" fn ocr_pointer(
    edit: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    epoch: usize,
    start: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(edit, Some(ocr_pointer), epoch);
        return DefSubclassProc(edit, msg, wp, lp);
    }
    let press = matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK);
    let drag = start != NO_PRESS && matches!(msg, WM_MOUSEMOVE | WM_LBUTTONUP);
    if !press && !drag && msg != WM_MOUSEACTIVATE {
        if start != NO_PRESS && matches!(msg, WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS) {
            let _ = SetWindowSubclass(edit, Some(ocr_pointer), epoch, NO_PRESS);
        }
        return DefSubclassProc(edit, msg, wp, lp);
    }
    let mut flags = 0;
    let eligible = !super::session_end::blocks_input(msg)
        && !super::translation_gesture::modifiers()
        && GetWindowSubclass(edit, Some(key), DONE as usize, Some(&mut flags)).as_bool()
        && flags == epoch
        && SendMessageW(edit, EM_GETMODIFY, None, None).0 == 0;
    if msg == WM_MOUSEACTIVATE {
        // A blur notice may still be queued. Do not reactivate the old EDIT
        // before the original press can reach its pin (nor eat the press).
        if eligible
            && GetFocus() != edit
            && matches!((lp.0 >> 16) as u32, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK)
        {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        return DefSubclassProc(edit, msg, wp, lp);
    }
    if eligible && msg == WM_LBUTTONDOWN && GetFocus() == edit {
        // Preserve an ordinary caret click. Only promote an actual drag.
        let _ = SetWindowSubclass(edit, Some(ocr_pointer), epoch, lp.0 as u32 as usize);
        return DefSubclassProc(edit, msg, wp, lp);
    }
    let origin = if press { lp } else { LPARAM(start as isize) };
    if eligible && drag && GetCapture() == edit {
        let dx = (lp.0 as i16 as f32) - (origin.0 as i16 as f32);
        let dy = ((lp.0 >> 16) as i16 as f32) - ((origin.0 >> 16) as i16 as f32);
        if dx.hypot(dy) * 96. < 3. * GetDpiForWindow(edit) as f32 {
            return DefSubclassProc(edit, msg, wp, lp);
        }
    }
    let _ = SetWindowSubclass(edit, Some(ocr_pointer), epoch, NO_PRESS);
    if eligible && (press || GetCapture() == edit) && forward_ocr_press(edit, origin, msg, wp, lp) {
        return LRESULT(0);
    }
    DefSubclassProc(edit, msg, wp, lp)
}

unsafe fn forward_ocr_press(edit: HWND, start: LPARAM, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    let Ok(owner) = GetParent(edit).and_then(|popup| GetWindow(popup, GW_OWNER)) else {
        return false;
    };
    let screen = |p: LPARAM| {
        let mut pt = POINT {
            x: p.0 as i16 as i32,
            y: (p.0 >> 16) as i16 as i32,
        };
        ClientToScreen(edit, &mut pt).as_bool().then_some(pt)
    };
    let (Some(mut origin), Some(mut current)) = (screen(start), screen(lp)) else {
        return false;
    };
    let packed = |p: POINT| Some(LPARAM(p.x as u16 as isize | ((p.y as u16 as isize) << 16)));
    // Reject spare paper outside the row. Resolve both points before the
    // owner's normal press path settles and destroys this owned popup.
    if SendMessageW(owner, WM_NCHITTEST, None, packed(origin)).0 != HTCLIENT as isize
        || !ScreenToClient(owner, &mut origin).as_bool()
        || !ScreenToClient(owner, &mut current).as_bool()
    {
        return !IsWindow(Some(edit)).as_bool();
    }
    SendMessageW(owner, WM_LBUTTONDOWN, Some(WPARAM(1)), packed(origin));
    if GetCapture() == owner && matches!(msg, WM_MOUSEMOVE | WM_LBUTTONUP) {
        SendMessageW(owner, msg, Some(wp), packed(current));
    }
    !IsWindow(Some(edit)).as_bool() || GetCapture() == owner
}

pub(super) struct Notice {
    pub(super) commit: bool,
    pub(super) blur: bool,
}

type Text = (Vec<u16>, Vec<(u32, u32)>);
fn read(hwnd: HWND) -> Result<Text> {
    let n = unsafe { GetWindowTextLengthW(hwnd) };
    if !(0..=LIMIT as i32).contains(&n) {
        return Err(Error::new(E_INVALIDARG, "Invalid translation edit length"));
    }
    let mut buffer = vec![0; n as usize + 1];
    if n != unsafe { GetWindowTextW(hwnd, &mut buffer) } {
        return Err(Error::new(E_FAIL, "Translation edit changed during read"));
    }
    let mut units = Vec::with_capacity(n as usize);
    let mut crlf = Vec::new();
    let mut source = buffer[..n as usize].iter().copied().enumerate().peekable();
    while let Some((i, unit)) = source.next() {
        if unit == 13 && source.next_if(|(_, next)| *next == 10).is_some() {
            crlf.push((units.len() as u32, i as u32));
        }
        units.push(if unit == 13 { 10 } else { unit });
    }
    Ok((units, crlf))
}

unsafe fn cancel(input: HWND) {
    let mut flags = 0;
    if GetWindowSubclass(input, Some(key), DONE as usize, Some(&mut flags)).as_bool() {
        post(input, flags, CANCEL);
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
        && (wp.0 == VK_ESCAPE.0 as usize
            || wp.0 == VK_RETURN.0 as usize && GetKeyState(VK_SHIFT.0 as i32) >= 0)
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
    if let Ok(owner) = GetParent(hwnd).and_then(|popup| GetWindow(popup, GW_OWNER)) {
        if let Err(error) = PostMessageW(
            Some(owner),
            msg,
            WPARAM(flags & !1),
            LPARAM(hwnd.0 as isize),
        ) {
            eprintln!("native-translation-edit-post: {error}");
        }
    }
}
