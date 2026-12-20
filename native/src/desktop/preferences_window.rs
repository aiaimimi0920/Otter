//! Borderless Direct2D Preferences top-level window (`Otter.PreferencesWindow`): lifecycle,
//! modal loop, hover/scroll/drag routing, and keyboard dispatch. EDIT hosting & hit actions live
//! in `preferences_window_edits`.
use super::{
    pin_layer_tree_paint::gdi_rgb,
    preferences_actions::{self, CacheCleanup, UpdateEvent, CACHE_TIMER, UPDATE_TIMER},
    preferences_geometry::compute_layout,
    preferences_layout::{initial_bounds, Draft, EditSlot, Hit, Page, PrefsState, HEADER_H},
    preferences_paint,
    preferences_theme::{px, Fonts, CONTROL, LINE, TEXT},
};
use crate::{
    shortcut_policy::{ALT, CTRL, SHIFT},
    ui_text::text,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Once,
};
use windows::{
    core::{w, BOOL, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{
                DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
                DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            },
            Gdi::*,
        },
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const CLASS: windows::core::PCWSTR = w!("Otter.PreferencesWindow");
static REGISTER: Once = Once::new();

pub(super) struct WindowHost {
    pub(super) state: PrefsState,
    pub(super) dpi: u32,
    pub(super) edits: [HWND; EditSlot::COUNT],
    pub(super) alive: Arc<AtomicBool>,
    pub(super) cleanup: Option<CacheCleanup>,
    pub(super) updates: Option<std::sync::mpsc::Receiver<UpdateEvent>>,
    pub(super) syncing_naming: bool,
    pub(super) pending_popup: Option<(Hit, RECT)>,
    pub(super) menu: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    edit_bg: HBRUSH,
    pub(super) fonts: Fonts,
}

impl WindowHost {
    unsafe fn new(page: Page, initial: Draft, dpi: u32) -> Self {
        let fonts = Fonts::create(dpi);
        Self {
            state: PrefsState::new(page, initial),
            dpi,
            edits: [HWND::default(); EditSlot::COUNT],
            alive: Arc::new(AtomicBool::new(true)),
            cleanup: None,
            updates: None,
            syncing_naming: false,
            pending_popup: None,
            menu: None,
            edit_bg: CreateSolidBrush(gdi_rgb(CONTROL)),
            fonts,
        }
    }
}

impl Drop for WindowHost {
    fn drop(&mut self) {
        unsafe {
            if !self.edit_bg.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.edit_bg.0));
            }
        }
    }
}

pub(super) unsafe fn create_window(
    owner: HWND,
    page: Page,
    anchor: Option<POINT>,
    initial: Draft,
) -> Option<(HWND, Box<WindowHost>)> {
    register_class();
    let (x, y, w, h, dpi) = initial_bounds(
        owner,
        anchor,
        super::preferences_layout::WIN_W,
        super::preferences_layout::WIN_H,
    );
    let mut host = Box::new(WindowHost::new(page, initial, dpi));
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_APPWINDOW,
        CLASS,
        &HSTRING::from(text("preferences-title")),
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
    let dark: BOOL = true.into();
    let corner = DWMWCP_ROUND.0 as u32;
    let border = gdi_rgb(LINE).0;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        (&dark as *const BOOL).cast(),
        size_of::<BOOL>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&corner as *const u32).cast(),
        size_of::<u32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        (&border as *const u32).cast(),
        size_of::<u32>() as u32,
    );
    host.init_edits(hwnd);
    if host.edits.iter().any(|ctl| ctl.is_invalid()) {
        let _ = DestroyWindow(hwnd);
        return None;
    }
    if (*host).state.page == Page::About && (*host).state.draft.runtime_prefs.auto_update {
        host.start_update(hwnd, None);
    }
    Some((hwnd, host))
}

pub(super) unsafe fn run_modal(
    owner: HWND,
    page: Page,
    anchor: Option<POINT>,
    initial: Draft,
) -> Option<Draft> {
    let Some((hwnd, mut host)) = create_window(owner, page, anchor, initial) else {
        return None;
    };
    let had_owner = !owner.0.is_null() && IsWindowEnabled(owner).as_bool();
    if had_owner {
        let _ = EnableWindow(owner, false);
    }
    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    let _ = SetForegroundWindow(hwnd);
    let _ = SetFocus(Some(hwnd));

    let mut msg = MSG::default();
    let mut deferred: Option<MSG> = None;
    while IsWindow(Some(hwnd)).as_bool() && !(*host).state.done {
        if let Some((hit, rc)) = host.pending_popup.take() {
            if matches!(hit, Hit::BeautifyConfig | Hit::WmConfig) {
                super::preferences_window_edits::configure(hwnd, &mut *host, hit);
            } else {
                deferred = super::preferences_selects::run(hwnd, &mut *host, hit, rc);
            }
            continue;
        }
        let res = if let Some(click) = deferred.take() {
            if !IsWindow(Some(click.hwnd)).as_bool() {
                continue;
            }
            msg = click;
            BOOL(1)
        } else {
            GetMessageW(&mut msg, None, 0, 0)
        };
        if res.0 <= 0 {
            if res.0 == 0 {
                PostQuitMessage(msg.wParam.0 as i32);
            }
            break;
        }
        if msg.message == WM_KEYDOWN
            && (msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd).as_bool())
            && (msg.wParam.0 as u16 == VK_ESCAPE.0 || msg.wParam.0 as u16 == VK_RETURN.0)
            && IsWindow(Some(hwnd)).as_bool()
            && (*host).state.armed_slot.is_none()
        {
            if msg.wParam.0 as u16 == VK_ESCAPE.0 {
                (*host).state.done = true;
                continue;
            }
            if msg.wParam.0 as u16 == VK_RETURN.0 {
                (*host).handle_hit(hwnd, Hit::Apply, RECT::default());
                continue;
            }
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let result = if IsWindow(Some(hwnd)).as_bool() {
        (*host).state.result.take()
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

fn register_class() {
    REGISTER.call_once(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lp.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowHost;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let host = &mut *ptr;
    if matches!(msg, WM_CANCELMODE | WM_CLOSE | WM_NCDESTROY | WM_DPICHANGED)
        || (msg == WM_ACTIVATE && wp.0 as u16 == WA_INACTIVE as u16)
    {
        host.pending_popup = None;
        if let Some(active) = host.menu.as_ref() {
            active.set(false);
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
    match msg {
        WM_DPICHANGED => {
            if let Some(resize) = super::preferences_dpi::Resize::suggested(
                wp,
                lp,
                super::preferences_layout::WIN_W,
                super::preferences_layout::WIN_H,
            ) {
                let scroll = host.state.scroll as i64 * resize.dpi as i64 / host.dpi as i64;
                if host.state.thumb_drag.take().is_some() {
                    let _ = ReleaseCapture();
                }
                host.state.hover = None;
                host.dpi = resize.dpi;
                resize.apply(hwnd, &host.edits, &mut host.fonts);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let max = compute_layout(&host.state, rc, host.dpi)
                    .scroll_thumb
                    .map_or(0, |(_, _, max)| max);
                host.state.scroll = scroll.clamp(0, max as i64) as i32;
                host.sync_edits(hwnd);
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            host.alive.store(false, Ordering::Release);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = KillTimer(Some(hwnd), UPDATE_TIMER);
            host.updates = None;
            let _ = KillTimer(Some(hwnd), CACHE_TIMER);
            host.cleanup = None;
            host.state.done = true;
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == CACHE_TIMER => {
            host.poll_cache_cleanup(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
            return LRESULT(0);
        }
        WM_TIMER
            if wp.0 == UPDATE_TIMER
                && host.state.open_select.is_none()
                && IsWindowEnabled(hwnd).as_bool() =>
        {
            host.poll_update(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
            return LRESULT(0);
        }
        WM_CLOSE => {
            host.state.done = true;
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            preferences_paint::paint(hwnd, &host.state, host.dpi);
            return LRESULT(0);
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            preferences_paint::paint_to_dc(hwnd, &host.state, host.dpi, HDC(wp.0 as _));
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
            if let Some(slot) = EditSlot::from_id(id) {
                match notify {
                    EN_SETFOCUS => {
                        host.state.focused_edit = Some(slot);
                        if matches!(
                            slot,
                            EditSlot::NameSave | EditSlot::NameDrag | EditSlot::NameClip
                        ) {
                            host.state.active_naming = slot;
                            host.refresh_naming_preview();
                        }
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    EN_KILLFOCUS => {
                        if host.state.focused_edit == Some(slot) {
                            host.state.focused_edit = None;
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                    EN_CHANGE if !host.syncing_naming => {
                        if matches!(
                            slot,
                            EditSlot::NameSave
                                | EditSlot::NameDrag
                                | EditSlot::NameClip
                                | EditSlot::NameTitleLen
                        ) {
                            host.state.draft.naming.sticker_save_pattern =
                                host.read_edit(EditSlot::NameSave);
                            host.state.draft.naming.drag_export_pattern =
                                host.read_edit(EditSlot::NameDrag);
                            host.state.draft.naming.clipboard_file_pattern =
                                host.read_edit(EditSlot::NameClip);
                            if let Ok(len) = host.read_edit(EditSlot::NameTitleLen).trim().parse() {
                                host.state.draft.naming.title_max_length = len;
                            }
                            host.state.naming_preset_idx =
                                super::preferences_selects::detect_naming_preset(
                                    &host.state.draft.naming,
                                );
                            if host.state.naming_preset_idx == 0 {
                                host.state.custom_naming = host.state.draft.naming.clone();
                            }
                            host.refresh_naming_preview();
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
        }
        WM_MOUSEWHEEL => {
            let delta = (wp.0 >> 16) as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let lay = compute_layout(&host.state, rc, host.dpi);
            if let Some((_, _, max_s)) = lay.scroll_thumb {
                host.state.scroll =
                    (host.state.scroll - (delta * px(host.dpi, 38)) / 120).clamp(0, max_s);
                host.sync_edits(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (
                (lp.0 & 0xffff) as i16 as i32,
                ((lp.0 >> 16) & 0xffff) as i16 as i32,
            );
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let lay = compute_layout(&host.state, rc, host.dpi);
            if let Some(hit) = lay.hit_test(x, y) {
                if hit == Hit::Scrollbar {
                    host.state.thumb_drag = Some((y, host.state.scroll));
                    SetCapture(hwnd);
                    return LRESULT(0);
                }
                let hit_rc = lay.rect_of(hit).unwrap_or_default();
                host.handle_hit(hwnd, hit, hit_rc);
                return LRESULT(0);
            }
            if host.state.armed_slot.take().is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            if y < px(host.dpi, HEADER_H) {
                let _ = ReleaseCapture();
                super::preferences_dpi::drag(hwnd, x, y);
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            host.state.thumb_drag = None;
        }
        WM_LBUTTONUP => {
            if host.state.thumb_drag.take().is_some() {
                let _ = ReleaseCapture();
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = (
                (lp.0 & 0xffff) as i16 as i32,
                ((lp.0 >> 16) & 0xffff) as i16 as i32,
            );
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let lay = compute_layout(&host.state, rc, host.dpi);
            if let Some((start_y, start_scroll)) = host.state.thumb_drag {
                if let Some((_, travel, max_s)) = lay.scroll_thumb {
                    let delta = (((y - start_y) as i64 * max_s as i64) / travel as i64) as i32;
                    host.state.scroll = (start_scroll + delta).clamp(0, max_s);
                    host.sync_edits(hwnd);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }
            let next = lay.hit_test(x, y);
            if next != host.state.hover {
                host.state.hover = next;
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
            if host.state.hover.take().is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT => {
            let cur = if host.state.hover.is_some() {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            if let Ok(h) = LoadCursorW(None, cur) {
                SetCursor(Some(h));
                return LRESULT(1);
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if host.state.armed_slot.is_some() => {
            let vk = wp.0 as u32;
            if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5b | 0x5c | 0xa0..=0xa5) {
                return LRESULT(0);
            }
            let down = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
            let mut mods = 0u8;
            if down(VK_MENU) {
                mods |= ALT;
            }
            if down(VK_CONTROL) {
                mods |= CTRL;
            }
            if down(VK_SHIFT) {
                mods |= SHIFT;
            }
            let win = down(VK_LWIN) || down(VK_RWIN);
            if preferences_actions::record_shortcut_key(hwnd, &mut host.state, vk, mods, win) {
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
