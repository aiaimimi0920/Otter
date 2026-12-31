//! Pointer delivery, checked clipboard publication and annotation palette synchronization.
use super::{close, session, Session};
use crate::{
    desktop::{pin_palette_card, State},
    stroke_style::Color,
};
use otter_core::pin_palette_layout::{Dock, Hit};
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, IsWindowVisible, LoadCursorW, SetCursor, WindowFromPoint,
    IDC_ARROW, IDC_HAND, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CONTEXTMENU, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

pub(super) unsafe fn hover(owner: HWND, entry: &Session, next_hit: Option<Hit>) {
    let hit_changed = entry.hovered_hit.replace(next_hit) != next_hit;
    let next_color = match next_hit {
        Some(Hit::Color(i)) => Some(i),
        _ => None,
    };
    let color_changed = entry.hovered.replace(next_color) != next_color;
    if !hit_changed && !color_changed {
        return;
    }
    if color_changed {
        entry.mask.take();
        entry.worker.request(next_color);
        let _ = InvalidateRect(Some(owner), None, false);
    }
    entry.popup.invalidate();
}

pub(super) unsafe fn under_pointer(entry: &Session) -> bool {
    let mut point = POINT::default();
    GetCursorPos(&mut point).is_ok() && WindowFromPoint(point) == entry.popup.hwnd.get()
}

pub(super) unsafe fn reset_pointer(owner: HWND, entry: &Session) {
    entry.pressed.set(None);
    hover(owner, entry, None);
}

pub(super) unsafe fn pointer(
    owner: HWND,
    state: &State,
    entry: &Rc<Session>,
    msg: u32,
    lp: LPARAM,
) -> bool {
    if matches!(msg, WM_MOUSELEAVE | WM_CANCELMODE | WM_CAPTURECHANGED) {
        if msg == WM_MOUSELEAVE {
            entry.tracking.set(false);
        }
        reset_pointer(owner, entry);
        return true;
    }
    if !matches!(
        msg,
        WM_MOUSEMOVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
            | WM_CONTEXTMENU
    ) {
        return false;
    }
    if !entry.evidence.current(state) {
        close(owner, state);
        return true;
    }
    if msg == WM_CONTEXTMENU || state.file_dialog.get() || state.modals.blocked() {
        entry.pressed.set(None);
        return true;
    }
    let Some(ready) = entry.ready.borrow().clone() else {
        return true;
    };
    let hwnd = entry.popup.hwnd.get();
    let mut rect = RECT::default();
    if GetClientRect(hwnd, &mut rect).is_err() {
        return true;
    }
    let point = [lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32];
    let hit = Dock::new(
        rect.right,
        GetDpiForWindow(owner),
        ready.palette.swatches.len(),
    )
    .hit(point);
    if !entry.tracking.get() {
        let mut track = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        entry.tracking.set(TrackMouseEvent(&mut track).is_ok());
    }
    if msg == WM_MOUSEMOVE {
        hover(owner, entry, hit);
        if let Ok(cur) = LoadCursorW(None, if hit.is_some() { IDC_HAND } else { IDC_ARROW }) {
            SetCursor(Some(cur));
        }
        return true;
    }
    let button = u32::from(matches!(msg, WM_RBUTTONDOWN | WM_RBUTTONUP));
    if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
        entry.pressed.set(hit.map(|hit| (button, hit)));
        return true;
    }
    if entry
        .pressed
        .take()
        .is_none_or(|(b, h)| button != b || Some(h) != hit)
    {
        return true;
    }
    if msg == WM_RBUTTONUP {
        if let Some(Hit::Color(i)) = hit {
            entry.base.set(matrix_base(entry.base.get(), i));
            entry.popup.invalidate();
        }
        return true;
    }
    let current = || {
        state.lifetime.owns(owner)
            && IsWindowVisible(hwnd).as_bool()
            && !state.file_dialog.get()
            && !state.modals.blocked()
            && session(state).is_some_and(|active| Rc::ptr_eq(&active, entry))
            && entry.evidence.current(state)
    };
    let result = match hit {
        Some(Hit::Color(i)) => {
            let rgb = ready.palette.swatches[i].rgb;
            crate::desktop::clipboard::copy_palette_checked(
                owner,
                &entry.format.get().describe(rgb),
                current,
            )
            .map(|()| {
                if current() {
                    apply_brush(owner, state, rgb);
                }
            })
        }
        Some(Hit::CopyCss) => {
            crate::desktop::clipboard::copy_palette_checked(owner, &ready.palette.css(), current)
        }
        Some(Hit::PinCard) if current() => ready.card.clone().and_then(|card| {
            pin_palette_card::open(
                owner,
                state,
                card,
                pin_palette_card::Origin::new(state, entry.evidence.clone(), entry.retired.clone()),
            )
        }),
        Some(Hit::Close) => {
            close(owner, state);
            Ok(())
        }
        _ => Ok(()),
    };
    if let Err(error) = result {
        eprintln!("native-pin-palette-action: {error}");
    }
    true
}

fn matrix_base(current: Option<usize>, i: usize) -> Option<usize> {
    (current != Some(i)).then_some(i)
}

pub(super) unsafe fn apply_brush(owner: HWND, state: &State, [r, g, b]: [u8; 3]) {
    if state.pin_locked.get() || state.group_locked.get() {
        return;
    }
    let color = Color(r, g, b);
    {
        let mut palette = state.edit_palette.borrow_mut();
        palette.active = neuro_mini_ui::Rgba::rgb(r, g, b);
        palette.sampled = Some(color);
    }
    {
        let mut canvas = state.canvas.borrow_mut();
        let style = canvas.editor.style().with_color(color);
        if canvas.tool == crate::editor::Tool::Text && canvas.tool_profiles.callout {
            canvas.tool_profiles.callout_style.record_from_style(style);
        }
        canvas.editor.set_style(style);
        state.appearance.remember_from_canvas(&mut canvas);
    }
    state.capture_history.borrow_mut().color(color);
    crate::desktop::text_input::inline::sync_active(owner, state);
}

#[cfg(test)]
#[test]
fn pin_palette_matrix_base_switches_and_same_swatch_disables_badges() {
    assert_eq!(matrix_base(Some(0), 0), None);
    assert_eq!(matrix_base(None, 4), Some(4));
    assert_eq!(matrix_base(Some(4), 2), Some(2));
}

#[cfg(test)]
#[test]
fn pin_palette_swatch_updates_color_and_history_only_when_unlocked() {
    let state = State::new(None, true).unwrap();
    let original = state.canvas.borrow().editor.style();
    let hwnd = HWND::default();
    unsafe {
        apply_brush(hwnd, &state, [40, 50, 60]);
    }
    assert_eq!(
        state.canvas.borrow().editor.style(),
        original.with_color(Color(40, 50, 60))
    );
    assert_eq!(state.edit_palette.borrow().sampled, Some(Color(40, 50, 60)));
    assert_eq!(state.capture_history.borrow().data.colors[0].hex, "#28323c");
    for group in [false, true] {
        state.pin_locked.set(!group);
        state.group_locked.set(group);
        unsafe {
            apply_brush(hwnd, &state, [2, 4, 6]);
        }
        assert_eq!(
            state.canvas.borrow().editor.style().color(),
            Color(40, 50, 60)
        );
        assert_eq!(state.capture_history.borrow().data.colors.len(), 1);
    }
}
