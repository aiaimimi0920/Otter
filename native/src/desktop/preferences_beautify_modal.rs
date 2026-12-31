//! Borderless Beautify template sheet using the Preferences draft theme,
//! interactive gradient swatches, segmented ratio/header pills, and live numeric preview.
use super::{
    graphite::SheetTheme,
    preferences_beautify_modal_layout::{MHit, MLayout, MSlot, HEADERS, MOD_H, MOD_W, RATIOS},
    preferences_beautify_modal_paint as paint,
    preferences_focus::{self as focus, SheetKey},
    preferences_theme::*,
};
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    app_settings_document::{
        BeautifyPresets, BeautifySavedTemplate, BACKGROUNDS, MAX_PADDING, MAX_RADIUS, MAX_STRENGTH,
    },
    desktop::color_dialog,
    stroke_style::Color,
    ui_text::text,
};
use std::sync::Once;
use windows::core::{w, HSTRING};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[cfg(test)]
pub(super) use super::preferences_beautify_modal_layout::default_template;

const CLASS: windows::core::PCWSTR = w!("Otter.PrefsBeautifyModal");
static REGISTER: Once = Once::new();

struct ModalHost {
    tpl: BeautifySavedTemplate,
    presets: BeautifyPresets,
    auto_balance: bool,
    syncing_edits: bool,
    dpi: u32,
    hover: Option<MHit>,
    key_hit: Option<MHit>,
    focused: Option<MSlot>,
    edits: [HWND; 3],
    skin: SheetTheme,
    fonts: Fonts,
    error: String,
    result: Option<(BeautifySavedTemplate, BeautifyPresets)>,
    done: bool,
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
    pub(super) unsafe fn open(
        owner: HWND,
        current_presets: &BeautifyPresets,
        mode: neuro_mini_ui::theme::Preference,
    ) -> Option<Self> {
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
        let (x, y, w, h, dpi) =
            super::preferences_layout::initial_bounds(owner, None, MOD_W, MOD_H);
        let fonts = Fonts::create(dpi);
        let presets = current_presets.clone();
        let tpl = presets.active_slot().template.clone();
        let auto_balance = presets.active_slot().auto_balance;
        let mut host = Box::new(ModalHost {
            tpl,
            presets,
            auto_balance,
            syncing_edits: false,
            dpi,
            hover: None,
            key_hit: None,
            focused: None,
            edits: [HWND::default(); 3],
            skin: SheetTheme::new(mode, dpi).ok()?,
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
        // Keep Settings modals capturable (WDA_NONE) alongside PreferencesWindow.
        host.skin.install(hwnd);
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

    pub(super) unsafe fn take_result(
        &mut self,
    ) -> Option<(BeautifySavedTemplate, BeautifyPresets)> {
        IsWindow(Some(self.hwnd))
            .as_bool()
            .then(|| self.host.result.take())
            .flatten()
    }

    pub(super) unsafe fn translate(&mut self, msg: &MSG) -> bool {
        let host = &self.host;
        match focus::sheet_key(
            self.hwnd,
            msg,
            host.key_hit,
            &host.edits,
            host.done,
            (MHit::Confirm, MHit::Cancel),
            |rc| focus::beautify(&MLayout::compute(&host.tpl, &host.presets, rc, host.dpi)),
        ) {
            SheetKey::Pass => return false,
            SheetKey::Focus(hit) => self.host.key_hit = hit,
            SheetKey::Invoke(hit) => self.host.handle_hit(self.hwnd, hit),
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
    unsafe fn init_edits(&mut self, hwnd: HWND) {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let lay = MLayout::compute(&self.tpl, &self.presets, rc, self.dpi);
        self.edits = super::preferences_beautify_modal_presets::create_edits(
            hwnd,
            &self.tpl,
            &lay,
            self.fonts.mono,
        );
    }

    unsafe fn read_num(&self, slot: MSlot) -> Option<u32> {
        super::preferences_beautify_modal_presets::read_num(&self.edits, slot as usize)
    }

    unsafe fn sync_edits_from_tpl(&mut self) {
        self.syncing_edits = true;
        super::preferences_beautify_modal_presets::sync_edits(&self.edits, &self.tpl);
        self.syncing_edits = false;
    }

    fn flush_active_slot(&mut self) {
        let slot = self.presets.active_slot_mut();
        slot.template = self.tpl.clone();
        slot.auto_balance = self.auto_balance;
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
        self.flush_active_slot();
    }

    unsafe fn validate_numbers(&mut self, hwnd: HWND) -> bool {
        let (Some(p), Some(rd), Some(st)) = (
            self.read_num(MSlot::Padding),
            self.read_num(MSlot::Radius),
            self.read_num(MSlot::Strength),
        ) else {
            self.error = text("preferences-beautify-invalid").into();
            let _ = InvalidateRect(Some(hwnd), None, false);
            return false;
        };
        if p > MAX_PADDING as u32 || rd > MAX_RADIUS as u32 || st > MAX_STRENGTH as u32 {
            self.error = text("preferences-beautify-invalid").into();
            let _ = InvalidateRect(Some(hwnd), None, false);
            return false;
        }
        self.tpl.padding = p;
        self.tpl.radius = rd;
        self.tpl.strength = st as u8;
        self.flush_active_slot();
        true
    }

    unsafe fn confirm(&mut self, hwnd: HWND) {
        if !self.validate_numbers(hwnd) {
            return;
        }
        self.result = Some((self.tpl.clone(), self.presets.clone()));
        self.done = true;
    }

    unsafe fn handle_hit(&mut self, hwnd: HWND, hit: MHit) {
        match hit {
            MHit::Close | MHit::Cancel => {
                self.done = true;
                let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            }
            MHit::Confirm => {
                self.confirm(hwnd);
                if self.done {
                    let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
                }
            }
            MHit::Preset(_) | MHit::PresetAdd | MHit::PresetDel => {
                if !matches!(hit, MHit::PresetDel) && !self.validate_numbers(hwnd) {
                    return;
                }
                if super::preferences_beautify_modal_presets::apply_preset_hit(
                    hit,
                    &mut self.presets,
                    &mut self.tpl,
                    &mut self.auto_balance,
                    text("beautify-preset-custom"),
                ) {
                    self.sync_edits_from_tpl();
                    self.error.clear();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            MHit::Enable => {
                self.tpl.enabled = !self.tpl.enabled;
                self.flush_active_slot();
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            MHit::AutoBalance => {
                self.auto_balance = !self.auto_balance;
                self.flush_active_slot();
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            MHit::BgSwatch(i) => {
                if let Some(&bg) = BACKGROUNDS.get(i) {
                    self.tpl.background = bg.into();
                    self.flush_active_slot();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            MHit::ColorA | MHit::ColorB => {
                let ci = usize::from(hit == MHit::ColorB);
                let c = self.tpl.colors[ci];
                if let Some(Color(cr, cg, cb)) =
                    color_dialog::choose_for_form(hwnd, Color(c[0], c[1], c[2]), &self.skin.form)
                {
                    self.tpl.colors[ci] = [cr, cg, cb];
                    self.flush_active_slot();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            MHit::Ratio(i) => {
                if let Some(&rat) = RATIOS.get(i) {
                    self.tpl.ratio = rat;
                    self.flush_active_slot();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            MHit::Header(i) => {
                if let Some(&hdr) = HEADERS.get(i) {
                    self.tpl.header = hdr;
                    self.flush_active_slot();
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
        let _scope = Frame::enter(self.skin.form.theme());
        let lay = MLayout::compute(&self.tpl, &self.presets, local, self.dpi);
        paint::paint_modal(
            hdc,
            local,
            self.dpi,
            &self.tpl,
            &self.presets,
            self.auto_balance,
            &lay,
            self.hover,
            self.key_hit,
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
        WM_SETTINGCHANGE | WM_THEMECHANGED => host.skin.refresh(hwnd),
        WM_DPICHANGED => {
            if let Some(resize) = super::preferences_dpi::Resize::suggested(wp, lp, MOD_W, MOD_H) {
                host.hover = None;
                host.dpi = resize.dpi;
                resize.apply(hwnd, &host.edits, &mut host.fonts);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let layout = MLayout::compute(&host.tpl, &host.presets, rc, host.dpi);
                super::preferences_beautify_modal_presets::reposition_edits(&host.edits, &layout);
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
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC
            if lp.0 != 0 && host.edits.contains(&HWND(lp.0 as _)) =>
        {
            return host.skin.form.edit_color(HWND(lp.0 as _), HDC(wp.0 as _));
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            let notify = ((wp.0 >> 16) & 0xffff) as u32;
            if let Some(slot) = MSlot::from_id(id) {
                match notify {
                    EN_SETFOCUS => {
                        host.key_hit = None;
                        host.focused = Some(slot);
                    }
                    EN_KILLFOCUS if host.focused == Some(slot) => host.focused = None,
                    EN_CHANGE if !host.syncing_edits => {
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
            if host.key_hit.take().is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            let x = (lp.0 & 0xffff) as i16 as i32;
            let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let lay = MLayout::compute(&host.tpl, &host.presets, rc, host.dpi);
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
            let next = MLayout::compute(&host.tpl, &host.presets, rc, host.dpi).hit_test(x, y);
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
