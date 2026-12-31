//! Nested custom-menu message pump; capture belongs only to this root panel, and commands deliver after exit.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging as wm;
const TIMER: usize = 0x4f4d54;
#[cfg(test)]
thread_local! {
    // Observation only: do not replace foreground admission or create a test menu.
    pub(crate) static COMPACT_REQUEST: std::cell::Cell<Option<HWND>> = const { std::cell::Cell::new(None) };
}

/// Callers first establish the application modal gate and recheck targets afterward; never borrow editing models across this call.
/// Do not take other windows' foreground or existing drag capture.
pub fn track(owner: HWND, tree: Vec<Item>, point: POINT) -> Result<Option<usize>> {
    track_live(owner, tree, point, |_| Ok(()))
}
pub fn track_compact(owner: HWND, tree: Vec<Item>, point: POINT) -> Result<Option<usize>> {
    #[cfg(test)]
    COMPACT_REQUEST.set(Some(owner));
    let foreground = unsafe { GetForegroundWindow() };
    if unsafe { GetAncestor(owner, GA_ROOT) } != foreground {
        return Err(Error::new(E_ACCESSDENIED, "Menu owner is not foreground"));
    }
    run_updated(
        owner,
        tree,
        point,
        foreground,
        (|_| Ok(foreground), |_| {}),
        |_| Ok(()),
        false,
        120,
    )
}

pub fn track_slim(owner: HWND, tree: Vec<Item>, point: POINT) -> Result<Option<usize>> {
    let foreground = unsafe { GetForegroundWindow() };
    if unsafe { GetAncestor(owner, GA_ROOT) } != foreground {
        return Err(Error::new(E_ACCESSDENIED, "Menu owner is not foreground"));
    }
    run_updated_with(
        owner,
        tree,
        point,
        foreground,
        (&mut |_| Ok(foreground), &mut |_| {}),
        &mut |_| Ok(()),
        false,
        0,
        true,
    )
}

/// Dynamic-menu callbacks only query local completion channels; no blocking, business-model borrows, or direct command execution.
pub fn track_live(
    owner: HWND,
    tree: Vec<Item>,
    point: POINT,
    update: impl FnMut(&mut Cascade) -> Result<()>,
) -> Result<Option<usize>> {
    let foreground = unsafe { GetForegroundWindow() };
    unsafe {
        if GetAncestor(owner, GA_ROOT) != foreground {
            return Err(Error::new(E_ACCESSDENIED, "Menu owner is not foreground"));
        }
    }
    run_updated(
        owner,
        tree,
        point,
        foreground,
        (|_| Ok(foreground), |_| {}),
        update,
        false,
        120,
    )
}

/// Auto-measured dark-themed popup menu for frameless Live windows: activates `owner` cleanly
/// and sizes the single-column panel tightly around its items and right-aligned shortcuts.
pub fn track_auto_width(owner: HWND, tree: Vec<Item>, point: POINT) -> Result<Option<usize>> {
    unsafe {
        let root_owner = GetAncestor(owner, GA_ROOT);
        if GetForegroundWindow() != root_owner {
            let _ = SetForegroundWindow(root_owner);
        }
        let foreground = GetForegroundWindow();
        if foreground != root_owner {
            return track_tray(owner, tree, point);
        }
        run_auto_width(owner, tree, point, foreground)
    }
}

// Keep foreground admission separate from the shared panel and its modal message pump.
pub(crate) fn run_auto_width(
    owner: HWND,
    tree: Vec<Item>,
    point: POINT,
    foreground: HWND,
) -> Result<Option<usize>> {
    run_updated(
        owner,
        tree,
        point,
        foreground,
        (|_| Ok(foreground), |_| {}),
        |_| Ok(()),
        true,
        0,
    )
}

/// Snapshot an `HMENU` and run the auto-sized dark right-angle cascade, returning `0` on cancel.
pub fn track_hmenu(owner: HWND, menu: HMENU, point: POINT) -> Result<usize> {
    let tree = super::super::snapshot(menu)?;
    Ok(track_auto_width(owner, tree, point)?.unwrap_or(0))
}

/// Only for explicit tray-menu gestures: activate the menu root, without restoring hidden business owners.
pub fn track_tray(owner: HWND, tree: Vec<Item>, point: POINT) -> Result<Option<usize>> {
    track_tray_live(owner, tree, point, |_| Ok(()))
}

pub fn track_tray_live(
    owner: HWND,
    tree: Vec<Item>,
    point: POINT,
    update: impl FnMut(&mut Cascade) -> Result<()>,
) -> Result<Option<usize>> {
    run_updated(
        owner,
        tree,
        point,
        unsafe { GetForegroundWindow() },
        (
            |root| unsafe {
                if !SetForegroundWindow(root).as_bool() || GetForegroundWindow() != root {
                    return Err(Error::new(E_ACCESSDENIED, "Tray menu activation denied"));
                }
                Ok(root)
            },
            |_| {},
        ),
        update,
        true,
        120,
    )
}

#[cfg(test)]
fn run(
    owner: HWND,
    tree: Vec<Item>,
    point: POINT,
    foreground: HWND,
    ready: impl FnOnce(HWND),
) -> Result<Option<usize>> {
    run_prepared(owner, tree, point, foreground, |_| Ok(foreground), ready)
}

#[cfg(test)]
fn run_prepared(
    owner: HWND,
    tree: Vec<Item>,
    point: POINT,
    foreground: HWND,
    prepare: impl FnOnce(HWND) -> Result<HWND>,
    ready: impl FnOnce(HWND),
) -> Result<Option<usize>> {
    run_updated(
        owner,
        tree,
        point,
        foreground,
        (prepare, ready),
        |_| Ok(()),
        false,
        120,
    )
}

#[inline]
fn run_updated(
    owner: HWND,
    tree: Vec<Item>,
    point: POINT,
    foreground: HWND,
    callbacks: (impl FnOnce(HWND) -> Result<HWND>, impl FnOnce(HWND)),
    mut update: impl FnMut(&mut Cascade) -> Result<()>,
    tray_mode: bool,
    width: u32,
) -> Result<Option<usize>> {
    let (prepare, ready) = callbacks;
    let mut prepare = Some(prepare);
    let mut ready = Some(ready);
    run_updated_with(
        owner,
        tree,
        point,
        foreground,
        (
            &mut |root| (prepare.take().expect("menu prepare called once"))(root),
            &mut |root| (ready.take().expect("menu ready called once"))(root),
        ),
        &mut update,
        tray_mode,
        width,
        false,
    )
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn run_updated_with(
    owner: HWND,
    tree: Vec<Item>,
    point: POINT,
    foreground: HWND,
    callbacks: (&mut dyn FnMut(HWND) -> Result<HWND>, &mut dyn FnMut(HWND)),
    update: &mut dyn FnMut(&mut Cascade) -> Result<()>,
    tray_mode: bool,
    width: u32,
    slim: bool,
) -> Result<Option<usize>> {
    let (prepare, ready) = callbacks;
    if !unsafe { GetCapture() }.is_invalid() {
        return Err(Error::new(E_ABORT, "Another pointer capture is active"));
    }
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW)? };
    let mut menu = Cascade::open_sized_with(owner, tree, point, tray_mode, width, slim)?;
    let root = menu.pages[0].panel.handle()?;
    let _wheel = menu.pages[0].panel.forward_owner_wheel(owner)?;
    let initial_foreground = foreground;
    let result = (|| {
        let foreground;
        unsafe {
            if GetForegroundWindow() != initial_foreground {
                return Err(Error::new(
                    E_ABORT,
                    "Menu foreground changed during creation",
                ));
            }
            foreground = prepare(root)?;
            if GetForegroundWindow() != foreground {
                return Err(Error::new(E_ABORT, "Menu activation changed"));
            }
            // Opening the popup and activating it can dispatch synchronous
            // messages. Recheck before taking capture from a newly started drag.
            if !GetCapture().is_invalid() {
                return Err(Error::new(E_ABORT, "Another pointer capture is active"));
            }
            SetCapture(root);
            if GetCapture() != root {
                return Err(Error::new(E_ABORT, "Menu capture was interrupted"));
            }
            // System sends no WM_SETCURSOR during capture; menus must set their own cursor rather than retain wait cursors.
            SetCursor(Some(cursor));
            // Timers check lifecycle only, never poll system clipboard; destroyed with the root HWND.
            if SetTimer(Some(root), TIMER, 30, None) == 0 {
                return Err(Error::from_win32());
            }
        }
        ready(root);
        let mut pressed_button = None;
        while !menu.closed() {
            if !menu.side.active(root, foreground) {
                menu.cancel();
                break;
            }
            update(&mut menu)?;
            if menu.navigation.pending.is_some() {
                return Err(Error::new(E_ABORT, "Menu navigation was not consumed"));
            }
            let side_before = menu.side.anchor;
            menu.poll()?;
            if !menu.side.events.is_empty()
                || (menu.side.anchor.is_some() && menu.side.anchor != side_before)
            {
                continue;
            }
            if menu.closed() {
                break;
            }
            if menu.navigation.pending.is_some() || menu.pending_delete.is_some() {
                continue;
            }
            let mut message = MSG::default();
            let status = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
            if status == -1 {
                return Err(Error::from_win32());
            }
            if status == 0 {
                unsafe {
                    PostQuitMessage(message.wParam.0 as i32);
                }
                menu.cancel();
                break;
            }
            // GetMessage may dispatch sent messages; recheck before consuming retrieved input.
            if menu.pages.iter().any(|page| !page.panel.alive())
                || !menu.side.active(root, foreground)
            {
                menu.cancel();
                break;
            }
            if unsafe { menu.side.dispatch_edit(root, &mut message) } {
                continue;
            }
            if menu.side.anchor.is_some()
                && matches!(message.message, wm::WM_CHAR | wm::WM_KEYDOWN)
                && !(message.message == WM_KEYDOWN
                    && matches!(message.wParam.0, 0x12 | 0x79 | 0x26 | 0x28))
            {
                if message.message == WM_KEYDOWN
                    && menu.side.edit.is_none()
                    && !matches!(message.wParam.0, 8 | 13 | 27)
                {
                    unsafe {
                        let _ = TranslateMessage(&message);
                    }
                }
                menu.side
                    .push(message.message, message.wParam.0, POINT::default());
                continue;
            }
            match message.message {
                WM_KEYDOWN | WM_SYSKEYDOWN => {
                    if matches!(message.wParam.0, 0x12 | 0x79) {
                        menu.cancel();
                    } else {
                        menu.key(message.wParam.0 as u32)?;
                        if !matches!(message.wParam.0, 0x0d | 0x20 | 0x1b | 0x25..=0x28) {
                            unsafe {
                                let _ = TranslateMessage(&message);
                            }
                        }
                    }
                }
                WM_CHAR | WM_SYSCHAR => menu.character(message.wParam.0 as u16)?,
                WM_KEYUP | WM_SYSKEYUP => {}
                wm::WM_LBUTTONDOWN
                | wm::WM_LBUTTONDBLCLK
                | wm::WM_RBUTTONDOWN
                | wm::WM_RBUTTONDBLCLK => {
                    if pressed_button.is_none() {
                        let mut normalized = message;
                        normalized.message =
                            if matches!(message.message, wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK)
                            {
                                WM_LBUTTONDOWN
                            } else {
                                WM_RBUTTONDOWN
                            };
                        pressed_button = Some(normalized.message);
                        menu.pointer(&normalized)?;
                    }
                }
                WM_LBUTTONUP | WM_RBUTTONUP => {
                    let down = if message.message == WM_LBUTTONUP {
                        WM_LBUTTONDOWN
                    } else {
                        WM_RBUTTONDOWN
                    };
                    if pressed_button == Some(down) {
                        pressed_button = None;
                        menu.pointer(&message)?;
                    }
                }
                WM_MOUSEMOVE => {
                    unsafe { SetCursor(Some(cursor)) };
                    menu.pointer(&message)?;
                }
                WM_MOUSEWHEEL => menu.pointer(&message)?,
                WM_MBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN => menu.cancel(),
                WM_MBUTTONUP => {}
                WM_TIMER if message.hwnd == root && message.wParam.0 == TIMER => {}
                _ => unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                },
            }
        }
        Ok(menu.take_command())
    })();
    menu.side.release_edit();
    // Reused raw root values must not release someone else's capture/timers.
    if menu.pages.first().is_some_and(|page| page.panel.alive()) {
        unsafe {
            let _ = KillTimer(Some(root), TIMER);
            if GetCapture() == root {
                let _ = ReleaseCapture();
            }
        }
    }
    menu.cancel();
    result
}

impl Cascade {
    pub(super) fn pointer(&mut self, message: &MSG) -> Result<()> {
        self.sync_geometry()?;
        if self.closed {
            return Ok(());
        }
        let mut point = POINT {
            x: message.lParam.0 as i16 as i32,
            y: (message.lParam.0 >> 16) as i16 as i32,
        };
        if message.message != WM_MOUSEWHEEL
            && !unsafe { ClientToScreen(message.hwnd, &mut point) }.as_bool()
        {
            self.cancel();
            return Ok(());
        }
        if let Some(b) = self.side.bounds {
            let inside =
                point.x >= b.left && point.x < b.right && point.y >= b.top && point.y < b.bottom;
            if self.side.dragging {
                if matches!(
                    message.message,
                    wm::WM_MOUSEMOVE | wm::WM_LBUTTONUP | wm::WM_MOUSEWHEEL
                ) {
                    self.side.push(message.message, message.wParam.0, point);
                    if message.message == WM_LBUTTONUP {
                        self.side.dragging = false;
                    }
                    self.retire_clicks();
                    return Ok(());
                }
                if message.message == WM_RBUTTONDOWN {
                    self.side.dragging = false;
                }
            } else if matches!(
                message.message,
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEWHEEL
            ) {
                if inside || (message.message == WM_MOUSEWHEEL && self.bar(0).is_none()) {
                    self.side.push(message.message, message.wParam.0, point);
                    self.retire_clicks();
                    return Ok(());
                }
                self.side.push(message.message, message.wParam.0, point);
                if message.message == WM_MOUSEWHEEL {
                    self.side.clear();
                }
            }
        }
        if let Some(view) = &self.preview {
            if point.x >= view.bounds.left
                && point.x < view.bounds.right
                && point.y >= view.bounds.top
                && point.y < view.bounds.bottom
            {
                for page in &self.pages {
                    page.panel.set_delete_hover(None);
                }
                if message.message == WM_MOUSEWHEEL {
                    let level = view.level;
                    self.event(level, Event::Wheel((message.wParam.0 >> 16) as i16))?;
                } else if matches!(
                    message.message,
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP
                ) {
                    self.retire_clicks();
                }
                return Ok(());
            }
        }
        let level = if matches!(message.message, WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP) {
            self.dragging()
        } else {
            None
        }
        .or_else(|| {
            self.pages.iter().rposition(|page| {
                point.x >= page.bounds.left
                    && point.x < page.bounds.right
                    && point.y >= page.bounds.top
                    && point.y < page.bounds.bottom
            })
        });
        if let Some(level) = level {
            for (other, page) in self.pages.iter().enumerate() {
                if other != level {
                    page.panel.set_delete_hover(None);
                }
            }
            let bounds = self.pages[level].bounds;
            let (x, y) = (point.x - bounds.left, point.y - bounds.top);
            let event = match message.message {
                WM_MOUSEMOVE => Event::Move(x, y),
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => Event::Down(x, y),
                WM_LBUTTONUP | WM_RBUTTONUP => Event::Up(x, y),
                _ => Event::Wheel((message.wParam.0 >> 16) as i16),
            };
            self.event(level, event)?;
            if message.message == WM_MOUSEWHEEL
                && self
                    .pages
                    .get(level)
                    .is_some_and(|page| page.layout.columns == 3)
            {
                self.event(level, Event::Move(x, y))?;
            }
        } else if matches!(message.message, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
            self.cancel();
        } else if matches!(message.message, WM_LBUTTONUP | WM_RBUTTONUP) {
            for page in &mut self.pages {
                page.pressed = None;
                page.delete_pressed = None;
            }
        } else if message.message == WM_MOUSEMOVE {
            self.aim = Default::default();
            self.preview = None;
            for page in &self.pages {
                page.panel.set_delete_hover(None);
            }
        }
        Ok(())
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "native_menu_modal_tests.rs"]
mod tests;
