//! Level-2 Direct2D Loom-style Beautify default template modal (`Otter.PrefsBeautifyModal`):
//! borderless obsidian popup matching `Otter.PreferencesWindow` chrome (no classic dialog frame),
//! interactive gradient swatches, segmented ratio/header pills, and live numeric preview.
use super::{
    pin_layer_tree_paint::gdi_rgb,
    preferences_beautify_modal_layout::{
        self as layout, MHit, MLayout, MSlot, HEADERS, MOD_H, MOD_W, RATIOS,
    },
    preferences_beautify_modal_paint as paint,
    preferences_theme::*,
};
use crate::{
    app_settings_document::{
        BeautifySavedTemplate, BACKGROUNDS, MAX_PADDING, MAX_RADIUS, MAX_STRENGTH,
    },
    desktop::color_dialog,
    stroke_style::Color,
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

pub(super) use layout::default_template;

const CLASS: windows::core::PCWSTR = w!("Otter.PrefsBeautifyModal");
static REGISTER: Once = Once::new();

struct ModalHost {
    tpl: BeautifySavedTemplate,
    dpi: u32,
    hover: Option<MHit>,
    focused: Option<MSlot>,
    edits: [HWND; 3],
    edit_bg: HBRUSH,
    fonts: Fonts,
    error: String,
    result: Option<BeautifySavedTemplate>,
    done: bool,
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

pub(super) unsafe fn configure(
    owner: HWND,
    current: Option<&BeautifySavedTemplate>,
) -> Option<BeautifySavedTemplate> {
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
    let (x, y, w, h, dpi) = super::preferences_layout::initial_bounds(owner, None, MOD_W, MOD_H);
    let fonts = Fonts::create(dpi);
    let tpl = current.cloned().unwrap_or_else(default_template);
    let mut host = Box::new(ModalHost {
        tpl,
        dpi,
        hover: None,
        focused: None,
        edits: [HWND::default(); 3],
        edit_bg: CreateSolidBrush(gdi_rgb(CONTROL)),
        fonts,
        error: String::new(),
        result: None,
        done: false,
    });
    // Use WINDOW_EX_STYLE(0) — never WS_EX_DLGMODALFRAME, which adds a classic gray Win32 dialog bezel.
    let Ok(hwnd) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        CLASS,
        &HSTRING::from(text("preferences-beautify-modal-title")),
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
    let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    layout::apply_dwm(hwnd);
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

    let mut msg = MSG::default();
    while IsWindow(Some(hwnd)).as_bool() && !(*host).done {
        let res = GetMessageW(&mut msg, None, 0, 0);
        if res.0 <= 0 {
            if res.0 == 0 {
                PostQuitMessage(msg.wParam.0 as i32);
            }
            break;
        }
        if msg.message == WM_KEYDOWN
            && (msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd).as_bool())
            && IsWindow(Some(hwnd)).as_bool()
        {
            if msg.wParam.0 as u16 == VK_ESCAPE.0 {
                (*host).done = true;
                continue;
            }
            if msg.wParam.0 as u16 == VK_RETURN.0 {
                (*host).confirm(hwnd);
                continue;
            }
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let result = if IsWindow(Some(hwnd)).as_bool() {
        (*host).result.take()
    } else {
        None
    };
    if had_owner && IsWindow(Some(owner)).as_bool() {
        let restore_focus = GetForegroundWindow() == hwnd;
        let _ = EnableWindow(owner, true);
        if restore_focus {
            let _ = SetForegroundWindow(owner);
        }
    }
    if IsWindow(Some(hwnd)).as_bool() {
        let _ = DestroyWindow(hwnd);
    }
    result
}

impl ModalHost {
    unsafe fn init_edits(&mut self, hwnd: HWND) {
        let vals = [
            self.tpl.padding.to_string(),
            self.tpl.radius.to_string(),
            self.tpl.strength.to_string(),
        ];
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let lay = MLayout::compute(&self.tpl, rc, self.dpi);
        for (i, &(_, _, er)) in lay.edit_boxes.iter().enumerate() {
            let style = WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE((ES_CENTER | ES_AUTOHSCROLL) as u32);
            let Ok(ctl) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                &HSTRING::from(vals[i].as_str()),
                style,
                er.left,
                er.top,
                (er.right - er.left).max(1),
                (er.bottom - er.top).max(1),
                Some(hwnd),
                Some(HMENU(MSlot::ALL[i].id() as usize as _)),
                None,
                None,
            ) else {
                continue;
            };
            SendMessageW(
                ctl,
                WM_SETFONT,
                Some(WPARAM(self.fonts.mono.0 as usize)),
                Some(LPARAM(0)),
            );
            SendMessageW(ctl, 0x00c5, Some(WPARAM(3)), Some(LPARAM(0)));
            self.edits[i] = ctl;
        }
    }

    unsafe fn read_num(&self, slot: MSlot) -> Option<u32> {
        let ctl = self.edits[slot as usize];
        let mut buf = [0u16; 16];
        let n = GetWindowTextW(ctl, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n]).trim().parse().ok()
    }

    unsafe fn sync_live_numbers(&mut self) {
        if let Some(p) = self.read_num(MSlot::Padding) {
            if p <= MAX_PADDING as u32 {
                self.tpl.padding = p;
            }
        }
        if let Some(rd) = self.read_num(MSlot::Radius) {
            if rd <= MAX_RADIUS as u32 {
                self.tpl.radius = rd;
            }
        }
        if let Some(st) = self.read_num(MSlot::Strength) {
            if st <= MAX_STRENGTH as u32 {
                self.tpl.strength = st as u8;
            }
        }
    }

    unsafe fn confirm(&mut self, hwnd: HWND) {
        let (Some(p), Some(rd), Some(st)) = (
            self.read_num(MSlot::Padding),
            self.read_num(MSlot::Radius),
            self.read_num(MSlot::Strength),
        ) else {
            self.error = text("preferences-beautify-invalid").into();
            let _ = InvalidateRect(Some(hwnd), None, false);
            return;
        };
        if p > MAX_PADDING as u32 || rd > MAX_RADIUS as u32 || st > MAX_STRENGTH as u32 {
            self.error = text("preferences-beautify-invalid").into();
            let _ = InvalidateRect(Some(hwnd), None, false);
            return;
        }
        self.tpl.padding = p;
        self.tpl.radius = rd;
        self.tpl.strength = st as u8;
        self.result = Some(self.tpl.clone());
        self.done = true;
    }

    unsafe fn handle_hit(&mut self, hwnd: HWND, hit: MHit) {
        match hit {
            MHit::Close | MHit::Cancel => self.done = true,
            MHit::Confirm => self.confirm(hwnd),
            MHit::Enable => {
                self.tpl.enabled = !self.tpl.enabled;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            MHit::BgSwatch(i) => {
                if let Some(&bg) = BACKGROUNDS.get(i) {
                    self.tpl.background = bg.into();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            MHit::ColorA | MHit::ColorB => {
                let ci = usize::from(hit == MHit::ColorB);
                let c = self.tpl.colors[ci];
                if let Some(Color(cr, cg, cb)) = color_dialog::choose(hwnd, Color(c[0], c[1], c[2]))
                {
                    self.tpl.colors[ci] = [cr, cg, cb];
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            MHit::Ratio(i) => {
                if let Some(&rat) = RATIOS.get(i) {
                    self.tpl.ratio = rat;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            MHit::Header(i) => {
                if let Some(&hdr) = HEADERS.get(i) {
                    self.tpl.header = hdr;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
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
        let lay = MLayout::compute(&self.tpl, local, self.dpi);
        paint::paint_modal(
            hdc,
            local,
            self.dpi,
            &self.tpl,
            &lay,
            self.hover,
            self.focused,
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
            if let Some(resize) = super::preferences_dpi::Resize::suggested(wp, lp, MOD_W, MOD_H) {
                host.hover = None;
                host.dpi = resize.dpi;
                resize.apply(hwnd, &host.edits, &mut host.fonts);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let layout = MLayout::compute(&host.tpl, rc, host.dpi);
                for (&edit, &(_, _, er)) in host.edits.iter().zip(&layout.edit_boxes) {
                    if !edit.is_invalid() {
                        let _ = SetWindowPos(
                            edit,
                            None,
                            er.left,
                            er.top,
                            er.right - er.left,
                            er.bottom - er.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            (*ptr).done = true;
            return LRESULT(0);
        }
        WM_CLOSE => {
            host.done = true;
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
        WM_CTLCOLOREDIT => {
            let dc = HDC(wp.0 as _);
            SetBkColor(dc, gdi_rgb(CONTROL));
            SetTextColor(dc, gdi_rgb(TEXT));
            return LRESULT(host.edit_bg.0 as isize);
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            let notify = ((wp.0 >> 16) & 0xffff) as u32;
            if let Some(slot) = MSlot::from_id(id) {
                match notify {
                    EN_SETFOCUS => host.focused = Some(slot),
                    EN_KILLFOCUS if host.focused == Some(slot) => host.focused = None,
                    EN_CHANGE => {
                        host.error.clear();
                        host.sync_live_numbers();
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
            let lay = MLayout::compute(&host.tpl, rc, host.dpi);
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
            let next = MLayout::compute(&host.tpl, rc, host.dpi).hit_test(x, y);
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
            let cur = if host.hover.is_some() {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            if let Ok(h) = LoadCursorW(None, cur) {
                SetCursor(Some(h));
                return LRESULT(1);
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
