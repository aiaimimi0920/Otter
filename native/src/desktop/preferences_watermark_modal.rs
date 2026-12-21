//! Level-2 Direct2D Loom-obsidian 3-tab Watermark configurator (`Otter.PrefsWatermarkModal`):
//! Visible watermark (live preview, 6 positions, color presets + picker, tile geometry),
//! Invisible blind watermark (DCT/DWT/LSB, strength, payload, passkey), and live blind Detector.
use super::{
    pin_layer_tree_paint::gdi_rgb,
    preferences_beautify_modal_layout::apply_dwm,
    preferences_theme::*,
    preferences_watermark_modal_layout::{WHit, WLayout, WSlot, WM_H, WM_W},
    preferences_watermark_modal_paint::{self as paint, DetectView},
};
use crate::{
    desktop::{export::watermark::Settings as Mark, watermark_detector},
    ui_text::text,
};
use std::sync::Once;
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const CLASS: windows::core::PCWSTR = w!("Otter.PrefsWatermarkModal");
pub(super) const DETECTOR_TIMER: usize = 0x574D;
static REGISTER: Once = Once::new();

pub(super) struct ModalHost {
    pub(super) mark: Mark,
    pub(super) tab: u8,
    pub(super) dpi: u32,
    pub(super) hover: Option<WHit>,
    pub(super) focused: Option<WSlot>,
    pub(super) edits: [HWND; WSlot::COUNT],
    pub(super) edit_bg: HBRUSH,
    pub(super) fonts: Fonts,
    pub(super) det_job: Option<watermark_detector::Job>,
    pub(super) det_selecting: bool,
    pub(super) det_status: String,
    pub(super) det_meta: String,
    pub(super) det_payload: String,
    pub(super) det_ok: bool,
    pub(super) error: String,
    pub(super) result: Option<Mark>,
    pub(super) done: bool,
}

impl Drop for ModalHost {
    fn drop(&mut self) {
        unsafe {
            if !self.edit_bg.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.edit_bg.0));
            }
        }
    }
}

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) struct Sheet {
    hwnd: HWND,
    owner: HWND,
    had_owner: bool,
    host: Box<ModalHost>,
}

impl Sheet {
    pub(super) unsafe fn open(owner: HWND, current: &Mark) -> Option<Self> {
        REGISTER.call_once(|| {
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                lpszClassName: CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });
        let (x, y, w, h, dpi) = super::preferences_layout::initial_bounds(owner, None, WM_W, WM_H);
        let fonts = Fonts::create(dpi);
        let mut host = Box::new(ModalHost {
            mark: current.clone(),
            tab: 0,
            dpi,
            hover: None,
            focused: None,
            edits: [HWND::default(); WSlot::COUNT],
            edit_bg: CreateSolidBrush(gdi_rgb(CONTROL)),
            fonts,
            det_job: None,
            det_selecting: false,
            det_status: text("watermark-detect-idle").into(),
            det_meta: String::new(),
            det_payload: String::new(),
            det_ok: false,
            error: String::new(),
            result: None,
            done: false,
        });
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            &HSTRING::from(text("watermark-title")),
            WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            x,
            y,
            w,
            h,
            if owner.0.is_null() { None } else { Some(owner) },
            None,
            None,
            Some(std::ptr::from_mut(&mut *host).cast()),
        ) else {
            return None;
        };
        // Keep Settings modals capturable (WDA_NONE) alongside PreferencesWindow.
        apply_dwm(hwnd);
        host.init_edits(hwnd);
        if host.edits.iter().any(|ctl| ctl.is_invalid()) {
            let _ = DestroyWindow(hwnd);
            return None;
        }
        let had_owner = !owner.0.is_null() && IsWindowEnabled(owner).as_bool();
        if had_owner {
            let _ = EnableWindow(owner, false);
        }
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        Some(Self {
            hwnd,
            owner,
            had_owner,
            host,
        })
    }

    #[cfg(test)]
    pub(super) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(super) unsafe fn focus(&self) {
        if IsWindow(Some(self.hwnd)).as_bool() {
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub(super) unsafe fn is_done(&self) -> bool {
        !IsWindow(Some(self.hwnd)).as_bool() || self.host.done
    }

    pub(super) unsafe fn take_result(&mut self) -> Option<Mark> {
        IsWindow(Some(self.hwnd))
            .as_bool()
            .then(|| self.host.result.take())
            .flatten()
    }

    pub(super) unsafe fn translate(&mut self, msg: &MSG) -> bool {
        if msg.message != WM_KEYDOWN
            || !IsWindow(Some(self.hwnd)).as_bool()
            || (msg.hwnd != self.hwnd && !IsChild(self.hwnd, msg.hwnd).as_bool())
        {
            return false;
        }
        let vk = msg.wParam.0 as u16;
        if vk == VK_ESCAPE.0 {
            self.host.done = true;
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            return true;
        }
        if vk == VK_RETURN.0 {
            self.host.confirm(self.hwnd);
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            return true;
        }
        false
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = KillTimer(Some(self.hwnd), DETECTOR_TIMER);
            }
            if self.had_owner && IsWindow(Some(self.owner)).as_bool() {
                let restore_focus = GetForegroundWindow() == self.hwnd;
                let _ = EnableWindow(self.owner, true);
                if restore_focus {
                    let _ = SetForegroundWindow(self.owner);
                }
            }
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

impl ModalHost {
    unsafe fn paint_dc(&self, hwnd: HWND, hdc: HDC) {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let local = r(
            0,
            0,
            (rc.right - rc.left).max(1),
            (rc.bottom - rc.top).max(1),
        );
        let lay = WLayout::compute(self.tab, &self.mark, local, self.dpi);
        let view = DetectView {
            busy: self.det_job.is_some() || self.det_selecting,
            status: &self.det_status,
            meta: &self.det_meta,
            payload: &self.det_payload,
            ok: self.det_ok,
        };
        paint::paint_modal(
            hdc,
            local,
            self.dpi,
            self.tab,
            &self.mark,
            &lay,
            self.hover,
            self.focused,
            &view,
            &self.error,
        );
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ModalHost;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let host = &mut *ptr;
    match msg {
        WM_DPICHANGED => {
            if let Some(resize) = super::preferences_dpi::Resize::suggested(wp, lp, WM_W, WM_H) {
                host.hover = None;
                host.dpi = resize.dpi;
                resize.apply(hwnd, &host.edits, &mut host.fonts);
                host.sync_edits(hwnd);
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            (*ptr).done = true;
            let _ = KillTimer(Some(hwnd), DETECTOR_TIMER);
            (*ptr).det_job = None;
            return LRESULT(0);
        }
        WM_CLOSE => {
            host.done = true;
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            host.paint_dc(hwnd, hdc);
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            host.paint_dc(hwnd, HDC(wp.0 as _));
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == DETECTOR_TIMER => {
            host.poll_detect(hwnd);
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(wp.0 as _);
            SetBkColor(dc, gdi_rgb(CONTROL));
            SetTextColor(dc, gdi_rgb(TEXT));
            return LRESULT(host.edit_bg.0 as isize);
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            let notify = ((wp.0 >> 16) & 0xffff) as u32;
            if let Some(slot) = WSlot::from_id(id) {
                match notify {
                    EN_SETFOCUS => host.focused = Some(slot),
                    EN_KILLFOCUS if host.focused == Some(slot) => host.focused = None,
                    EN_CHANGE => {
                        host.error.clear();
                        host.sync_live_from_edits(slot);
                    }
                    _ => return LRESULT(0),
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xffff) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let lay = WLayout::compute(host.tab, &host.mark, rc, host.dpi);
            if let Some(hit) = lay.hit_test(x, y) {
                host.handle_hit(hwnd, hit);
                return LRESULT(0);
            }
            if y < lay.header.bottom {
                let _ = ReleaseCapture();
                super::preferences_dpi::drag(hwnd, x, y);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xffff) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let next = WLayout::compute(host.tab, &host.mark, rc, host.dpi).hit_test(x, y);
            if next != host.hover {
                host.hover = next;
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if host.hover.take().is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT => {
            if let Ok(h) = LoadCursorW(
                None,
                if host.hover.is_some() {
                    IDC_HAND
                } else {
                    IDC_ARROW
                },
            ) {
                SetCursor(Some(h));
                return LRESULT(1);
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
