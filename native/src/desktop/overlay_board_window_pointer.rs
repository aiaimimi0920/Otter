//! Pointer capture for a standalone board; interruption discards only drafts.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};

#[derive(Default)]
pub(super) struct Capture {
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
    let out = st
        .board
        .try_borrow_mut()
        .map_or(BoardOutcome::Idle, |mut board| {
            board.handle_canvas_pointer(h, SCREEN_VP, msg, pt, wp.0 & 1 != 0, screen_pt, st.now())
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
