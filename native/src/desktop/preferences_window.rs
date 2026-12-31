//! Borderless Direct2D Preferences top-level window (`Otter.PreferencesWindow`): lifecycle,
//! modal loop, hover/scroll/drag routing, and keyboard dispatch. EDIT hosting & hit actions live
//! in `preferences_window_edits`.
use super::{
    graphite,
    preferences_actions::{self, UpdateEvent, UPDATE_TIMER},
    preferences_geometry::compute_layout,
    preferences_layout::{initial_bounds, Draft, EditSlot, Hit, Page, PrefsState, HEADER_H},
    preferences_paint,
    preferences_theme::{px, Fonts},
};
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    shortcut_policy::{ALT, CTRL, SHIFT},
    ui_text::text,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Once,
};
use std::{cell::RefCell, rc::Rc};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{InvalidateRect, HDC};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const CLASS: windows::core::PCWSTR = w!("Otter.PreferencesWindow");
static REGISTER: Once = Once::new();
pub(super) type Host = Rc<RefCell<WindowHost>>;

// The HWND and the session each own one reference. Nested destruction must
// also be able to stop a download while a callback is borrowing the draft.
struct Binding {
    host: Host,
    alive: Arc<AtomicBool>,
}

pub(super) struct WindowHost {
    pub(super) state: PrefsState,
    pub(super) wheel: super::preferences_scroll::Wheel,
    pub(super) dpi: u32,
    pub(super) edits: [HWND; EditSlot::COUNT],
    pub(super) alive: Arc<AtomicBool>,
    pub(super) updates: Option<std::sync::mpsc::Receiver<UpdateEvent>>,
    pub(super) download_progress: Option<Arc<crate::app_updater::DownloadProgress>>,
    pub(super) syncing_naming: bool,
    pub(super) key_hit: Option<Hit>,
    pub(super) pending_popup: Option<(Hit, RECT)>,
    pub(super) menu: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    pub(super) form: neuro_mini_ui::form::Form,
    pub(super) picker: [HWND; 3],
    pub(super) fonts: Fonts,
}

impl WindowHost {
    unsafe fn new(page: Page, initial: Draft, dpi: u32) -> Option<Self> {
        let fonts = Fonts::create(dpi);
        Some(Self {
            form: neuro_mini_ui::form::Form::new(
                graphite::resolve(initial.general.theme),
                neuro_mini_ui::theme::Density::Normal,
                dpi,
            )
            .ok()?,
            picker: [HWND::default(); 3],
            state: PrefsState::new(page, initial),
            wheel: Default::default(),
            dpi,
            edits: [HWND::default(); EditSlot::COUNT],
            alive: Arc::new(AtomicBool::new(true)),
            updates: None,
            download_progress: None,
            syncing_naming: false,
            key_hit: None,
            pending_popup: None,
            menu: None,
            fonts,
        })
    }
}

pub(super) unsafe fn create_window(
    owner: HWND,
    page: Page,
    anchor: Option<POINT>,
    initial: Draft,
) -> Option<(HWND, Host)> {
    register_class();
    let (x, y, w, h, dpi) = initial_bounds(
        owner,
        anchor,
        super::preferences_layout::WIN_W,
        super::preferences_layout::WIN_H,
    );
    let shared = Rc::new(RefCell::new(WindowHost::new(page, initial, dpi)?));
    let Ok(hwnd) = CreateWindowExW(
        WS_EX_APPWINDOW,
        CLASS,
        &HSTRING::from(text("preferences-title")),
        WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
        x,
        y,
        w,
        h,
        None,
        None,
        None,
        Some(std::ptr::from_ref(&shared).cast()),
    ) else {
        return None;
    };
    // Keep Preferences capturable (WDA_NONE) so users can screenshot Otter's own settings pages.
    let mut host = shared.borrow_mut();
    host.update_frame(hwnd);
    let corner = DWMWCP_ROUND.0 as u32;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&corner as *const u32).cast(),
        size_of::<u32>() as u32,
    );
    if host.create_picker(hwnd).is_err() {
        let _ = DestroyWindow(hwnd);
        return None;
    }
    host.init_edits(hwnd);
    if host.edits.iter().any(|ctl| ctl.is_invalid()) {
        let _ = DestroyWindow(hwnd);
        return None;
    }
    if (*host).state.page == Page::About && (*host).state.draft.runtime_prefs.auto_update {
        host.start_update(hwnd, None);
    }
    drop(host);
    IsWindow(Some(hwnd)).as_bool().then_some((hwnd, shared))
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
        let host = (&*cs.lpCreateParams.cast::<Host>()).clone();
        let alive = host.borrow().alive.clone();
        let binding = Box::new(Binding { host, alive });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(binding) as isize);
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Binding;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let shared = (*ptr).host.clone();
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let binding = Box::from_raw(ptr);
        binding.alive.store(false, Ordering::Release);
        let _ = KillTimer(Some(hwnd), UPDATE_TIMER);
    }
    let Ok(mut guard) = shared.try_borrow_mut() else {
        // Synchronous EDIT notifications during a programmatic refresh are
        // not new user edits. Replay focus transitions after the borrow ends.
        if msg == WM_COMMAND && matches!((wp.0 >> 16) as u32, EN_SETFOCUS | EN_KILLFOCUS)
            || msg == WM_CLOSE
        {
            let _ = PostMessageW(Some(hwnd), msg, wp, lp);
            return LRESULT(0);
        }
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let host = &mut *guard;
    if matches!(msg, WM_LBUTTONDOWN | WM_MOUSEWHEEL) && host.key_hit.take().is_some() {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    if matches!(msg, WM_CANCELMODE | WM_CLOSE | WM_NCDESTROY | WM_DPICHANGED)
        || (msg == WM_ACTIVATE && wp.0 as u16 == WA_INACTIVE as u16)
    {
        host.stop_scroll(hwnd);
        host.pending_popup = None;
        if let Some(active) = host.menu.as_ref() {
            active.set(false);
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
    match msg {
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            host.refresh_theme(hwnd, graphite::resolve(host.state.draft.general.theme));
        }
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
                if let Err(err) = host.form.set_dpi(host.dpi) {
                    eprintln!("preferences-dpi: {err}");
                }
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
            host.updates = None;
            host.download_progress = None;
            host.state.done = true;
            drop(guard);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_TIMER
            if wp.0 == UPDATE_TIMER
                && host.state.open_select.is_none()
                && IsWindowEnabled(hwnd).as_bool() =>
        {
            if host.poll_update(hwnd) && host.state.page == Page::About {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            host.state.cancel();
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _scope = super::preferences_theme::Frame::page(host.form.theme());
            preferences_paint::paint(hwnd, &host.state, host.dpi, host.key_hit);
            return LRESULT(0);
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            let _scope = super::preferences_theme::Frame::page(host.form.theme());
            preferences_paint::paint_to_dc(
                hwnd,
                &host.state,
                host.dpi,
                host.key_hit,
                HDC(wp.0 as _),
            );
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC
            if lp.0 != 0 && host.edits.contains(&HWND(lp.0 as _)) =>
        {
            return host.form.edit_color(HWND(lp.0 as _), HDC(wp.0 as _));
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            let notify = ((wp.0 >> 16) & 0xffff) as u32;
            if notify == BN_CLICKED && host.pick(hwnd, id, lp) {
                return LRESULT(0);
            }
            if let Some(slot) = EditSlot::from_id(id) {
                match notify {
                    EN_SETFOCUS => {
                        host.key_hit = None;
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
                            host.naming_changed();
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        } else if slot == EditSlot::VaultDir {
                            host.state.draft.runtime_prefs.vault_export.directory =
                                host.read_edit(EditSlot::VaultDir);
                        } else if slot == EditSlot::VaultTemplate {
                            host.state.draft.runtime_prefs.vault_export.template =
                                host.read_edit(EditSlot::VaultTemplate);
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
        }
        WM_TIMER if wp.0 == super::preferences_scroll::TIMER => {
            host.scroll_tick(hwnd);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            if host.wheel_input(hwnd, (wp.0 >> 16) as i16 as i32) {
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN => {
            host.stop_scroll(hwnd);
            let (x, y) = (
                (lp.0 & 0xffff) as i16 as i32,
                ((lp.0 >> 16) & 0xffff) as i16 as i32,
            );
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let lay = compute_layout(&host.state, rc, host.dpi);
            if let Some((hit, hit_rc)) = lay.hit_at(x, y) {
                if hit == Hit::Scrollbar {
                    host.state.thumb_drag = Some((y, host.state.scroll));
                    SetCapture(hwnd);
                    return LRESULT(0);
                }
                host.handle_hit(hwnd, hit, hit_rc);
                return LRESULT(0);
            }
            if host.state.armed_slot.take().is_some() {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            if y < px(host.dpi, HEADER_H) {
                drop(guard);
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
        // VK_SNAPSHOT is often delivered only on release.
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
            if host.state.armed_slot.is_some()
                && (matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) || wp.0 == 0x2c) =>
        {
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
    drop(guard);
    DefWindowProcW(hwnd, msg, wp, lp)
}
