//! Animation-only keyboard routing and HUD pointer capture. Static pins never enter this layer.
use super::{pin_anim_extract as output, pin_anim_player as player, State};
use otter_core::anim_playback_model::{Layout, Part};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetWindowRect, HTCLIENT, WM_CANCELMODE, WM_CAPTURECHANGED,
    WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCHITTEST, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
};

pub(super) fn allowed(state: &State) -> bool {
    if !state.anim_active.get()
        || state.inline_text.borrow().is_some()
        || state.modals.blocked()
        || state.file_dialog.get()
        || state.group_hidden.get()
        || state.resolved_display.borrow().is_some()
    {
        return false;
    }
    state.canvas.try_borrow().is_ok_and(|canvas| {
        canvas.pinned
            && !canvas.crop_mode
            && canvas.minified.is_none()
            && canvas.editor.draft().is_none()
            && canvas.editor.source_replaceable()
    })
}

pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    if !state.anim_active.get() {
        return None;
    }
    let done = Some(LRESULT(0));
    match msg {
        WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS => {
            end_scrub(hwnd, state, msg != WM_CAPTURECHANGED);
            return None;
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
            let mut cursor = POINT::default();
            let mut bounds = RECT::default();
            let inside = GetCursorPos(&mut cursor).is_ok()
                && GetWindowRect(hwnd, &mut bounds).is_ok()
                && cursor.x >= bounds.left
                && cursor.x < bounds.right
                && cursor.y >= bounds.top
                && cursor.y < bounds.bottom;
            set_hover(hwnd, state, inside);
            return None;
        }
        WM_LBUTTONUP if end_scrub(hwnd, state, true) => return done,
        _ => {}
    }
    if !matches!(
        msg,
        WM_KEYDOWN
            | WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_MOUSEMOVE
            | WM_NCMOUSEMOVE
            | WM_NCHITTEST
    ) {
        return None;
    }
    if !allowed(state) {
        return None;
    }
    let (control, visible, scrub) = {
        let anim = state.anim_pin.borrow();
        let s = anim.as_ref()?;
        (s.requested(), s.hud(), s.scrub)
    };
    if msg == WM_KEYDOWN {
        let active = |key: VIRTUAL_KEY| GetKeyState(key.0 as i32) < 0;
        let ctrl = active(VK_CONTROL);
        let shift = active(VK_SHIFT);
        if active(VK_MENU) {
            return None;
        }
        match VIRTUAL_KEY(wp.0 as u16) {
            VK_SPACE if !ctrl && !shift => {
                if lp.0 & (1 << 30) == 0 {
                    player::update(hwnd, state, Some(!control.playing), None);
                }
            }
            VK_LEFT | VK_RIGHT if !ctrl => {
                let delta = if wp.0 == VK_LEFT.0 as usize { -1 } else { 1 };
                step(
                    hwnd,
                    state,
                    control.step(delta * if shift { 5 } else { 1 }),
                    delta < 0,
                );
            }
            VK_HOME | VK_END if !ctrl && !shift => {
                let first = wp.0 == VK_HOME.0 as usize;
                step(hwnd, state, if first { 0 } else { control.last() }, first);
            }
            VIRTUAL_KEY(0x44) if ctrl && shift => {
                if lp.0 & (1 << 30) == 0 {
                    output::extract(hwnd, state);
                }
            }
            _ => return None,
        }
        return done;
    }
    // Preserve Ctrl selection and Shift drag-out, even over the presentation HUD.
    if GetKeyState(VK_CONTROL.0 as i32) < 0 || GetKeyState(VK_SHIFT.0 as i32) < 0 {
        return None;
    }
    if matches!(msg, WM_MOUSEMOVE | WM_NCMOUSEMOVE) {
        set_hover(hwnd, state, true);
        let mut track = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: if msg == WM_NCMOUSEMOVE {
                TME_LEAVE | TME_NONCLIENT
            } else {
                TME_LEAVE
            },
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        let _ = TrackMouseEvent(&mut track);
    }
    let mut point = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if matches!(msg, WM_NCHITTEST | WM_NCMOUSEMOVE) && !ScreenToClient(hwnd, &mut point).as_bool() {
        return None;
    }
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds).ok()?;
    let factor = 96.0 / GetDpiForWindow(hwnd).max(1) as f32;
    let layout = Layout::new(bounds.right as f32 * factor, bounds.bottom as f32 * factor)?;
    let point = [point.x as f32 * factor, point.y as f32 * factor];
    let hit = layout.hit(point);
    if msg == WM_MOUSEMOVE && scrub {
        if let Some((_, track)) = layout.parts().find(|(part, _)| *part == Part::Track) {
            let index = (track.fraction(point[0]) * control.last() as f32).round() as usize;
            if index != control.index {
                player::seek(hwnd, state, index, index < control.index);
            }
        }
        return done;
    }
    if !visible {
        return None;
    }
    if msg == WM_NCHITTEST && hit.is_some() {
        return Some(LRESULT(HTCLIENT as isize));
    }
    if !matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
        return None;
    }
    let (part, rect) = hit?;
    if msg == WM_LBUTTONDBLCLK {
        return done;
    }
    match part {
        Part::Toggle => player::update(hwnd, state, Some(!control.playing), None),
        Part::Previous => step(hwnd, state, control.step(-1), true),
        Part::Next => step(hwnd, state, control.step(1), false),
        Part::Rate => player::update(hwnd, state, None, Some(control.speed.next())),
        Part::Extract => output::extract(hwnd, state),
        Part::Track => {
            let _ = SetCapture(hwnd);
            if GetCapture() == hwnd {
                if let Some(s) = state.anim_pin.borrow_mut().as_mut() {
                    s.scrub = true;
                }
                let index = (rect.fraction(point[0]) * control.last() as f32).round() as usize;
                step(hwnd, state, index, index < control.index);
            }
        }
    }
    done
}

pub(super) unsafe fn step(hwnd: HWND, state: &State, index: usize, backwards: bool) {
    player::update(hwnd, state, Some(false), None);
    player::seek(hwnd, state, index, backwards);
}

unsafe fn end_scrub(hwnd: HWND, state: &State, release: bool) -> bool {
    let active = state
        .anim_pin
        .borrow_mut()
        .as_mut()
        .is_some_and(|s| std::mem::take(&mut s.scrub));
    if active && release && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    active
}

unsafe fn set_hover(hwnd: HWND, state: &State, hover: bool) {
    if state
        .anim_pin
        .borrow_mut()
        .as_mut()
        .is_some_and(|s| std::mem::replace(&mut s.hover, hover) != hover)
    {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
