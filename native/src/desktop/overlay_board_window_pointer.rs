//! Pointer capture for a standalone board; interruption discards only drafts.
use super::*;
use crate::desktop::{
    overlay_board::{ID_CLEAR, ID_SAVE_PIN},
    overlay_board_strip::ID_EXIT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};

#[derive(Default)]
pub(super) struct Capture {
    pub(super) context_armed: Cell<bool>,
    releasing: Cell<bool>,
    cancelled: Cell<bool>,
}

pub(super) fn clear_cancelled(st: &SessionState) {
    if st.pointer.cancelled.get() {
        if let Ok(mut board) = st.board.try_borrow_mut() {
            board.clear_transient();
            st.pointer.cancelled.set(false);
            st.dirty.set(true);
        }
    }
}

pub(super) unsafe fn dispatch(
    st: &SessionState,
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if matches!(
        msg,
        WM_CANCELMODE | WM_CAPTURECHANGED | WM_LBUTTONDOWN | WM_RBUTTONDOWN
    ) {
        st.pointer.context_armed.set(false);
    }
    if matches!(msg, WM_CANCELMODE | WM_CAPTURECHANGED) {
        if msg == WM_CANCELMODE || !st.pointer.releasing.get() {
            st.pointer.cancelled.set(true);
            clear_cancelled(st);
        }
        return DefWindowProcW(h, msg, wp, lp);
    }
    if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN) && st.inline_edit.borrow().is_some() {
        st.finish_inline(true);
        return LRESULT(0);
    }
    if st.screen_board && msg == WM_RBUTTONDOWN && (GetCapture() == h || wp.0 & 1 != 0) {
        st.pointer.cancelled.set(true);
        clear_cancelled(st);
        if GetCapture() == h {
            let _ = ReleaseCapture();
        }
        return LRESULT(0);
    }
    if msg == WM_LBUTTONDOWN {
        SetCapture(h);
    } else if msg == WM_LBUTTONUP && GetCapture() == h {
        // Our synchronous WM_CAPTURECHANGED must not cancel the stroke or
        // the next callout stage. A real external loss still invalidates it.
        st.pointer.releasing.set(true);
        let _ = ReleaseCapture();
        st.pointer.releasing.set(false);
    }
    clear_cancelled(st);
    let pt = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let b = st.bounds.get();
    let screen_pt = POINT {
        x: b.left + pt.x,
        y: b.top + pt.y,
    };
    if msg == WM_RBUTTONUP {
        if st.pointer.context_armed.replace(false) {
            show_context(st, h, screen_pt);
        }
        return LRESULT(0);
    }
    let out = st
        .board
        .try_borrow_mut()
        .map_or(BoardOutcome::Idle, |mut board| {
            let out = board.handle_canvas_pointer(
                h,
                SCREEN_VP,
                msg,
                pt,
                wp.0 & 1 != 0,
                screen_pt,
                st.now(),
            );
            if st.screen_board
                && msg == WM_RBUTTONDOWN
                && out == BoardOutcome::Idle
                && !board.prompt_active
                && !board.pass_through()
            {
                st.pointer.context_armed.set(true);
            }
            out
        });
    if msg == WM_LBUTTONUP {
        if let Some(strip) = st.strip.borrow().clone() {
            if let Ok(board) = st.board.try_borrow() {
                strip.refresh(&board);
            }
        }
    }
    st.apply_outcome(out, msg != WM_MOUSEMOVE);
    LRESULT(0)
}

pub(super) unsafe fn restore_toolbar(st: &SessionState) {
    // Pass-through removes canvas hit testing, including the way back to this menu.
    let strip = st.strip.borrow().clone();
    if let Some(strip) = strip {
        if !IsWindowVisible(strip.panel).as_bool() {
            strip.set_toolbar_visible(true);
        }
    }
}

pub(super) const TOOLBAR: u16 = 0x6114;

pub(super) fn menu_items(board: &OverlayBoard, visible: bool) -> Vec<crate::native_menu::Item> {
    let row = |id: u16, key, checked| {
        let label = if id == 0 {
            ""
        } else {
            crate::ui_text::text(key)
        };
        crate::native_menu::Item {
            command: id.into(),
            label: label.replace(" (Esc)", "\tEsc"),
            enabled: id != 0 && (id != ID_CLEAR || board.has_ink()),
            checked,
            separator: id == 0,
            radio: false,
            default: false,
            children: None,
            accent: None,
            preview: None,
            thumbnail: None,
            delete: None,
        }
    };
    vec![
        row(0x56, "board-tool-passthrough", board.pass_through()),
        row(TOOLBAR, "board-tool-toolbar", visible),
        row(ID_CLEAR, "board-tool-clear", false),
        row(ID_SAVE_PIN, "board-tool-capture-pin", false),
        row(0, "", false),
        row(ID_EXIT, "board-tool-exit", false),
    ]
}

unsafe fn show_context(st: &SessionState, h: HWND, pt: POINT) {
    let Some(strip) = st.strip.borrow().clone() else {
        return;
    };
    let items = {
        let Ok(board) = st.board.try_borrow() else {
            return;
        };
        if board.prompt_active || board.pass_through() || strip.popup_open.get() {
            return;
        }
        menu_items(&board, IsWindowVisible(strip.panel).as_bool())
    };
    // Drop all board borrows before entering the nested menu pump.
    strip.popup_open.set(true);
    let picked = crate::native_menu::cascade::track_slim(h, items, pt);
    strip.popup_open.set(false);
    if !st.closed.get() && st.canvas_hwnd.get() == h {
        if let Ok(Some(id)) = picked {
            apply_context(st, &strip, id);
        }
    }
}

pub(super) unsafe fn apply_context(st: &SessionState, strip: &OverlayStrip, id: usize) {
    if id == usize::from(TOOLBAR) {
        strip.set_toolbar_visible(!IsWindowVisible(strip.panel).as_bool());
        return;
    }
    let out = if id == 0x56 {
        let Ok(mut b) = st.board.try_borrow_mut() else {
            return;
        };
        b.on_key(id, false)
    } else {
        strip.dispatch_exec(&st.board, WPARAM(id), LPARAM(0), || !st.closed.get())
    };
    st.apply_outcome(out, true);
    if !st.closed.get() {
        if let Ok(board) = st.board.try_borrow() {
            strip.refresh(&board);
        }
    }
}
