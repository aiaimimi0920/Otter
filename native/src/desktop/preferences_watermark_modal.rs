//! One watermark configurator for a Preferences draft or a protected export.
//! Only export owns a real-image preview worker and the explicit default-save path.
use super::{
    graphite::SheetTheme,
    preferences_focus::{self as focus, SheetKey},
    preferences_theme::*,
    preferences_watermark_modal_layout::{WHit, WLayout, WSlot, WM_H, WM_W},
    preferences_watermark_modal_paint as paint,
};
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    desktop::{
        export::watermark::Settings as Mark, export_job::WatermarkContext, watermark_detector,
    },
    ui_text::text,
};
use std::sync::Once;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, HDC, PAINTSTRUCT};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const CLASS: windows::core::PCWSTR = w!("Otter.PrefsWatermarkModal");
pub(super) const DETECTOR_TIMER: usize = 0x574D;
pub(super) const PREVIEW_TIMER: usize = 0x574E;
static REGISTER: Once = Once::new();

pub(super) struct ModalHost {
    pub(super) mark: Mark,
    pub(super) tab: u8,
    pub(super) dpi: u32,
    pub(super) hover: Option<WHit>,
    pub(super) key_hit: Option<WHit>,
    pub(super) focused: Option<WSlot>,
    pub(super) edits: [HWND; WSlot::COUNT],
    pub(super) skin: SheetTheme,
    pub(super) fonts: Fonts,
    pub(super) context: Option<WatermarkContext>,
    pub(super) valid: bool,
    pub(super) xray: bool,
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

fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(in crate::desktop) struct Sheet {
    hwnd: HWND,
    owner: HWND,
    had_owner: bool,
    host: Box<ModalHost>,
}

impl Sheet {
    pub(super) unsafe fn open(
        owner: HWND,
        current: &Mark,
        mode: neuro_mini_ui::theme::Preference,
    ) -> Option<Self> {
        Self::create(owner, current, mode, None).ok()
    }

    pub(in crate::desktop) unsafe fn open_export(
        owner: HWND,
        current: &Mark,
        mode: neuro_mini_ui::theme::Preference,
        context: WatermarkContext,
    ) -> windows::core::Result<Self> {
        Self::create(owner, current, mode, Some(context))
    }

    unsafe fn create(
        owner: HWND,
        current: &Mark,
        mode: neuro_mini_ui::theme::Preference,
        context: Option<WatermarkContext>,
    ) -> windows::core::Result<Self> {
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
            tab: u8::from(context.is_some() && !current.enabled && current.invisible.enabled),
            dpi,
            hover: None,
            key_hit: None,
            focused: None,
            edits: [HWND::default(); WSlot::COUNT],
            skin: SheetTheme::new(mode, dpi)?,
            fonts,
            context,
            valid: false,
            xray: false,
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
        let hwnd = CreateWindowExW(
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
        )?;
        // Own the hidden HWND before any fallible operation. An export must never
        // display pixels, start a worker or disable its owner without protection.
        let mut sheet = Self {
            hwnd,
            owner,
            had_owner: false,
            host,
        };
        if sheet.host.context.is_some() {
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
            let mut affinity = 0;
            GetWindowDisplayAffinity(hwnd, &mut affinity)?;
            if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
                return Err(windows::core::Error::from(E_ACCESSDENIED));
            }
        }
        sheet.host.skin.install(hwnd);
        sheet.host.init_edits(hwnd)?;
        sheet.host.refresh_draft(hwnd);
        sheet.had_owner = !owner.0.is_null() && IsWindowEnabled(owner).as_bool();
        if sheet.had_owner {
            let _ = EnableWindow(owner, false);
        }
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        Ok(sheet)
    }

    pub(in crate::desktop) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    // The parent settles its asynchronous default write. Failure reopens this
    // exact draft; retry, this-export-only and cancel must all remain possible.
    pub(in crate::desktop) fn save_error(&mut self, message: String) {
        self.host.done = false;
        self.host.result = None;
        self.host.error = message;
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    pub(super) unsafe fn focus(&self) {
        if IsWindow(Some(self.hwnd)).as_bool() {
            let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub(in crate::desktop) unsafe fn is_done(&self) -> bool {
        !IsWindow(Some(self.hwnd)).as_bool() || self.host.done
    }

    pub(in crate::desktop) unsafe fn take_result(&mut self) -> Option<Mark> {
        IsWindow(Some(self.hwnd))
            .as_bool()
            .then(|| self.host.result.take())
            .flatten()
    }

    pub(in crate::desktop) unsafe fn translate(&mut self, msg: &MSG) -> bool {
        let host = &self.host;
        match focus::sheet_key(
            self.hwnd,
            msg,
            host.key_hit,
            &host.edits,
            host.done,
            (WHit::Confirm, WHit::Cancel),
            |rc| {
                focus::watermark(
                    &host.layout(rc),
                    host.mark.invisible.algorithm
                        == otter_core::invisible_watermark::Algorithm::Lsb,
                    host.det_selecting || host.det_job.is_some(),
                    !host.det_payload.is_empty(),
                )
            },
        ) {
            SheetKey::Pass => return false,
            SheetKey::Focus(hit) => self.host.key_hit = hit,
            SheetKey::Invoke(hit) => ModalHost::dispatch_hit(&mut *self.host, self.hwnd, hit),
        }
        true
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        unsafe {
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
    pub(super) fn layout(&self, client: RECT) -> WLayout {
        if self.context.is_some() {
            WLayout::for_context(self.tab, &self.mark, client, self.dpi, true)
        } else {
            WLayout::compute(self.tab, &self.mark, client, self.dpi)
        }
    }

    unsafe fn paint_dc(&self, hwnd: HWND, hdc: HDC) {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let local = r(
            0,
            0,
            (rc.right - rc.left).max(1),
            (rc.bottom - rc.top).max(1),
        );
        let _scope = Frame::enter(self.skin.form.theme());
        paint::paint_modal(hdc, local, &self.layout(local), self);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        // Let USER32 initialize the accessible window title even on this frameless popup.
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ModalHost;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let host = &mut *ptr;
    match msg {
        WM_SETTINGCHANGE | WM_THEMECHANGED => host.skin.refresh(hwnd),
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
            let _ = KillTimer(Some(hwnd), PREVIEW_TIMER);
            (*ptr).det_job = None;
            (*ptr).context = None;
            return DefWindowProcW(hwnd, msg, wp, lp);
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
        WM_TIMER if wp.0 == PREVIEW_TIMER => {
            host.poll_preview(hwnd);
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC
            if lp.0 != 0 && host.edits.contains(&HWND(lp.0 as _)) =>
        {
            return host.skin.form.edit_color(HWND(lp.0 as _), HDC(wp.0 as _));
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            let notify = ((wp.0 >> 16) & 0xffff) as u32;
            if let Some(slot) = WSlot::from_id(id) {
                if lp.0 == 0 || host.edits[slot as usize] != HWND(lp.0 as _) {
                    return LRESULT(0);
                }
                match notify {
                    EN_SETFOCUS => {
                        host.key_hit = None;
                        host.focused = Some(slot);
                    }
                    EN_KILLFOCUS if host.focused == Some(slot) => host.focused = None,
                    EN_CHANGE if !matches!(slot, WSlot::DetKey | WSlot::DetOut) => {
                        host.refresh_draft(hwnd)
                    }
                    _ => return LRESULT(0),
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            if host.done || !IsWindowEnabled(hwnd).as_bool() {
                return LRESULT(0);
            }
            if host.key_hit.take().is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            let x = (lp.0 & 0xffff) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let lay = host.layout(rc);
            if let Some(hit) = lay.hit_test(x, y) {
                ModalHost::dispatch_hit(ptr, hwnd, hit);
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
            let next = host.layout(rc).hit_test(x, y);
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
