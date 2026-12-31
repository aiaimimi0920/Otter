//! Captionless, buttonless Pin-aligned inline `EDIT` layer (`InlineBoardEdit`) for `OverlayBoard`:
//! attaches directly at the canvas click/box/callout coordinates, auto-grows via DirectWrite as you type,
//! preserves full Chinese IME composition, and commits on click-outside / `Ctrl+Enter` (or cancels on `Esc`).
#[cfg(test)]
use crate::text_annotation::{TextAlignV, TextAnnotation, TextBox, TextFont};
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    desktop::overlay_board_callout::InlineDraftSpec,
    stroke_style::Color,
    text_annotation::TextAlignH,
    viewport::{Point, Viewport},
};
use std::{cell::Cell, sync::OnceLock};
use windows::core::{w, Result, HSTRING};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_SETLIMITTEXT, EM_SETRECT, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

pub(in crate::desktop) const INLINE_EDIT_MSG: u32 = WM_APP + 0x5F;
pub(in crate::desktop) const INLINE_RESIZE: usize = 1;
pub(in crate::desktop) const INLINE_COMMIT: usize = 2;
pub(in crate::desktop) const INLINE_CANCEL: usize = 3;
const EDIT_SUBCLASS_ID: usize = 0x4F42_4945;
const EN_CHANGE_CODE: usize = 0x0300;

struct InlineHostState {
    notify_hwnd: HWND,
    edit_hwnd: Cell<HWND>,
    bg_bgr: COLORREF,
    fg_bgr: COLORREF,
    border_bgr: Option<COLORREF>,
    composing: Cell<bool>,
    shown_ready: Cell<bool>,
}

pub(in crate::desktop) struct InlineBoardEdit {
    popup_hwnd: HWND,
    edit_hwnd: HWND,
    hfont: HFONT,
    raw: *mut InlineHostState,
    pub spec: InlineDraftSpec,
}

fn bgr(Color(r, g, b): Color) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

fn ensure_inline_class() -> Result<()> {
    static REG: OnceLock<bool> = OnceLock::new();
    if REG.get().is_some() {
        return Ok(());
    }
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(inline_popup_proc),
            hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
            hCursor: LoadCursorW(None, IDC_IBEAM)?,
            lpszClassName: w!("Otter.OverlayBoard.InlineEdit"),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
    let _ = REG.set(true);
    Ok(())
}

unsafe extern "system" fn inline_popup_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(h, GWLP_USERDATA, cs.lpCreateParams as isize);
    }
    let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *const InlineHostState;
    if ptr.is_null() {
        return DefWindowProcW(h, msg, wp, lp);
    }
    let st = &*ptr;
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let mut rc = RECT::default();
            if !dc.is_invalid() && GetClientRect(h, &mut rc).is_ok() {
                let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
                SetDCBrushColor(dc, st.bg_bgr);
                FillRect(dc, &rc, brush);
                if let Some(border) = st.border_bgr {
                    SetDCBrushColor(dc, border);
                    FrameRect(dc, &rc, brush);
                }
            }
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(wp.0 as _);
            let _ = SetBkColor(dc, st.bg_bgr);
            let _ = SetTextColor(dc, st.fg_bgr);
            SetDCBrushColor(dc, st.bg_bgr);
            LRESULT(GetStockObject(DC_BRUSH).0 as isize)
        }
        WM_COMMAND if (wp.0 >> 16) & 0xFFFF == EN_CHANGE_CODE => {
            let _ = PostMessageW(
                Some(st.notify_hwnd),
                INLINE_EDIT_MSG,
                WPARAM(INLINE_RESIZE),
                LPARAM(h.0 as isize),
            );
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xFFFF) == WA_INACTIVE as usize => {
            let next = HWND(lp.0 as *mut _);
            if st.shown_ready.get()
                && !st.composing.get()
                && next != h
                && next != st.edit_hwnd.get()
            {
                let _ = PostMessageW(
                    Some(st.notify_hwnd),
                    INLINE_EDIT_MSG,
                    WPARAM(INLINE_COMMIT),
                    LPARAM(h.0 as isize),
                );
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    let ptr = data as *const InlineHostState;
    if !ptr.is_null() {
        let st = &*ptr;
        if matches!(msg, WM_IME_STARTCOMPOSITION | WM_IME_ENDCOMPOSITION) {
            st.composing.set(msg == WM_IME_STARTCOMPOSITION);
        }
        if msg == WM_KEYDOWN && !st.composing.get() {
            let vk = wp.0 as u16;
            let popup = GetParent(hwnd).unwrap_or_default();
            if vk == VK_ESCAPE.0 {
                let _ = PostMessageW(
                    Some(st.notify_hwnd),
                    INLINE_EDIT_MSG,
                    WPARAM(INLINE_CANCEL),
                    LPARAM(popup.0 as isize),
                );
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 && GetKeyState(VK_CONTROL.0 as i32) < 0 {
                let _ = PostMessageW(
                    Some(st.notify_hwnd),
                    INLINE_EDIT_MSG,
                    WPARAM(INLINE_COMMIT),
                    LPARAM(popup.0 as isize),
                );
                return LRESULT(0);
            }
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

impl InlineBoardEdit {
    pub unsafe fn spawn(
        owner_hwnd: HWND,
        notify_hwnd: HWND,
        viewport: Viewport,
        spec: InlineDraftSpec,
        initial_doc_size: Point,
    ) -> Result<Self> {
        ensure_inline_class()?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let fill = spec.style.fill().unwrap_or(Color(18, 22, 29));
        let is_callout = spec.is_callout();
        let border_bgr = (!is_callout).then_some(bgr(Color(217, 255, 56)));
        let raw = Box::into_raw(Box::new(InlineHostState {
            notify_hwnd,
            edit_hwnd: Cell::new(HWND::default()),
            bg_bgr: bgr(fill),
            fg_bgr: bgr(spec.style.color()),
            border_bgr,
            composing: Cell::new(false),
            shown_ready: Cell::new(false),
        }));

        let popup_hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("Otter.OverlayBoard.InlineEdit"),
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            Some(owner_hwnd),
            None,
            Some(instance),
            Some(raw.cast()),
        ) {
            Ok(h) => h,
            Err(e) => {
                drop(Box::from_raw(raw));
                return Err(e);
            }
        };

        let destroy_popup = || {
            SetWindowLongPtrW(popup_hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(popup_hwnd);
            drop(Box::from_raw(raw));
        };
        let mut affinity = 0;
        if GetWindowDisplayAffinity(owner_hwnd, &mut affinity).is_ok() && affinity != 0 {
            let protect = SetWindowDisplayAffinity(popup_hwnd, WINDOW_DISPLAY_AFFINITY(affinity))
                .and_then(|()| {
                    let mut actual = 0;
                    GetWindowDisplayAffinity(popup_hwnd, &mut actual)?;
                    if actual != affinity {
                        return Err(windows::core::Error::from(E_ACCESSDENIED));
                    }
                    Ok(())
                });
            if let Err(error) = protect {
                destroy_popup();
                return Err(error);
            }
        }

        let align_style = match spec.align_h {
            TextAlignH::Left => ES_LEFT as u32,
            TextAlignH::Center => ES_CENTER as u32,
            TextAlignH::Right => ES_RIGHT as u32,
        };
        let hscroll = if spec.geometry.is_none() {
            ES_AUTOHSCROLL as u32
        } else {
            0
        };
        let edit_hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE(
                    (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32 | align_style | hscroll,
                ),
            1,
            1,
            1,
            1,
            Some(popup_hwnd),
            None,
            Some(instance),
            None,
        ) {
            Ok(eh) => eh,
            Err(e) => {
                destroy_popup();
                return Err(e);
            }
        };
        (*raw).edit_hwnd.set(edit_hwnd);
        let _ = SetWindowSubclass(
            edit_hwnd,
            Some(edit_subclass_proc),
            EDIT_SUBCLASS_ID,
            raw as usize,
        );

        let scale = viewport.scale.max(0.25);
        let hfont = CreateFontW(
            -(spec.font.font_size() * scale).round().clamp(10.0, 512.0) as i32,
            0,
            0,
            0,
            if spec.font.bold() {
                FW_BOLD.0 as i32
            } else {
                FW_MEDIUM.0 as i32
            },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            &HSTRING::from(spec.font.family()),
        );
        if !hfont.is_invalid() {
            SendMessageW(edit_hwnd, WM_SETFONT, Some(WPARAM(hfont.0 as usize)), None);
        }
        SendMessageW(edit_hwnd, EM_SETLIMITTEXT, Some(WPARAM(16384)), None);
        let crlf_init = spec
            .initial_text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\n', "\r\n");
        let _ = SetWindowTextW(edit_hwnd, &HSTRING::from(crlf_init));

        let inst = Self {
            popup_hwnd,
            edit_hwnd,
            hfont,
            raw,
            spec,
        };
        inst.place(owner_hwnd, viewport, initial_doc_size);
        let _ = ShowWindow(popup_hwnd, SW_SHOW);
        let _ = SetForegroundWindow(popup_hwnd);
        let _ = SetFocus(Some(edit_hwnd));
        SendMessageW(
            edit_hwnd,
            EM_SETSEL,
            Some(WPARAM(usize::MAX)),
            Some(LPARAM(-1)),
        );
        (*raw).shown_ready.set(true);
        Ok(inst)
    }

    pub fn popup_hwnd(&self) -> HWND {
        self.popup_hwnd
    }

    pub unsafe fn current_text(&self) -> String {
        if !IsWindow(Some(self.edit_hwnd)).as_bool() {
            return String::new();
        }
        let len = GetWindowTextLengthW(self.edit_hwnd).max(0) as usize;
        if len == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(self.edit_hwnd, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..n.min(len)])
    }

    pub unsafe fn place(&self, owner_hwnd: HWND, viewport: Viewport, doc_size: Point) {
        if !IsWindow(Some(self.popup_hwnd)).as_bool() {
            return;
        }
        let scale = viewport.scale.max(0.25);
        let mut origin = POINT {
            x: (self.spec.origin.x * scale + viewport.origin.x).round() as i32,
            y: (self.spec.origin.y * scale + viewport.origin.y).round() as i32,
        };
        let _ = ClientToScreen(owner_hwnd, &mut origin);

        let min_doc_w = if self.spec.geometry.is_some() {
            32.0
        } else {
            (self.spec.font.font_size() * 5.5 + 16.0).max(88.0)
        };
        let min_doc_h = (self.spec.font.font_size() * 1.45 + 10.0).max(28.0);
        let mut w_px = (doc_size.x.max(min_doc_w) * scale).round() as i32;
        let mut h_px = (doc_size.y.max(min_doc_h) * scale).round() as i32;
        if self.spec.is_callout() {
            // Sit cleanly inside the canvas-drawn 1.6px callout border so there is zero double frame.
            origin.x += 2;
            origin.y += 2;
            w_px = (w_px - 4).max(24);
            h_px = (h_px - 4).max(20);
        }
        w_px = w_px.clamp(36, 4096);
        h_px = h_px.clamp(24, 2048);

        let _ = SetWindowPos(
            self.popup_hwnd,
            Some(HWND_TOPMOST),
            origin.x,
            origin.y,
            w_px,
            h_px,
            SWP_NOACTIVATE,
        );
        let pad = self
            .spec
            .geometry
            .map_or(5, |g| ((g.padding() - 1.0).max(3.0) * scale).round() as i32);
        let _ = SetWindowPos(
            self.edit_hwnd,
            None,
            1,
            1,
            (w_px - 2).max(1),
            (h_px - 2).max(1),
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        let inner = RECT {
            left: pad,
            top: (pad - 1).max(2),
            right: (w_px - 2 - pad).max(pad + 4),
            bottom: (h_px - 2 - (pad - 1).max(2)).max(pad + 4),
        };
        SendMessageW(
            self.edit_hwnd,
            EM_SETRECT,
            None,
            Some(LPARAM((&inner as *const RECT) as isize)),
        );
        let _ = InvalidateRect(Some(self.popup_hwnd), None, false);
    }
}

impl Drop for InlineBoardEdit {
    fn drop(&mut self) {
        unsafe {
            (*self.raw).shown_ready.set(false);
            if IsWindow(Some(self.edit_hwnd)).as_bool() {
                let _ = RemoveWindowSubclass(
                    self.edit_hwnd,
                    Some(edit_subclass_proc),
                    EDIT_SUBCLASS_ID,
                );
            }
            if IsWindow(Some(self.popup_hwnd)).as_bool() {
                SetWindowLongPtrW(self.popup_hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.popup_hwnd);
            }
            if !self.hfont.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.hfont.0));
            }
            drop(Box::from_raw(self.raw));
        }
    }
}

/// Measure text with the exact `TextFont`, alignment, leader color, and callout tip from Pin `ToolProfiles`.
#[cfg(test)]
pub(in crate::desktop) fn build_text_annotation(
    content: &str,
    font: &TextFont,
    align_h: TextAlignH,
    align_v: TextAlignV,
    leader: Option<(Color, f32)>,
    callout_tip: Option<Point>,
    min_width: Option<f32>,
) -> Option<(TextAnnotation, Point)> {
    use windows::Win32::Graphics::DirectWrite::*;
    let factory = unsafe { crate::desktop::annotation_text::shared_factory() }.ok()?;
    let wide_family = HSTRING::from(font.family());
    let wide_text: Vec<u16> = content.encode_utf16().collect();
    let wrap_w = min_width.unwrap_or(420.0).max(64.0);
    let (w, h) = unsafe {
        let fmt = factory
            .CreateTextFormat(
                &wide_family,
                None,
                if font.bold() {
                    DWRITE_FONT_WEIGHT_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font.font_size(),
                &HSTRING::new(),
            )
            .ok()?;
        let layout = factory
            .CreateTextLayout(&wide_text, &fmt, wrap_w, 480.0)
            .ok()?;
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m).ok()?;
        (
            min_width
                .unwrap_or(m.widthIncludingTrailingWhitespace.ceil() + 18.0)
                .max(64.0),
            (m.height.ceil() + 16.0).max(font.font_size() + 14.0),
        )
    };
    let tb = TextBox::new(w, 8.0)?.with_min_height(h)?;
    let mut ann = TextAnnotation::new(content, font.family(), font.font_size(), font.bold())?
        .with_geometry(Some(tb))
        .with_alignment(align_h, align_v);
    if let Some(tip) = callout_tip {
        ann = ann.with_callout(tip)?;
        if let Some(lc) = leader {
            ann = ann.with_leader_color(Some(lc))?;
        }
    }
    let size = unsafe { crate::desktop::annotation_text::measure(&ann) }
        .ok()
        .unwrap_or(Point { x: w, y: h });
    Some((ann, size))
}
