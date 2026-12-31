//! In-place pin input sessions; drafts live only in EDIT, reusing Pending identity checks and single-undo transactions on exit.
use super::{Pending, State};
use crate::desktop::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{desktop, text_annotation::TextAnnotation, viewport::Point};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
#[path = "text_box_draft.rs"]
pub(in crate::desktop) mod boxed;
#[path = "text_inline_keycap.rs"]
mod keycap;
#[path = "text_inline_messages.rs"]
mod messages;
#[path = "text_inline_paint.rs"]
mod paint;
#[path = "text_inline_restyle.rs"]
mod restyle;
pub(in crate::desktop) use restyle::sync_active;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "text_inline_tests.rs"]
mod tests;
#[path = "text_inline_window.rs"]
mod window;

pub(in crate::desktop) struct Session {
    pending: std::cell::RefCell<Pending>,
    ui: window::Window,
}
pub(in crate::desktop) unsafe fn begin(hwnd: HWND, state: &State, pending: Pending) -> Result<()> {
    if state.file_dialog.get() || state.group_locked.get() || state.session_end.paused() {
        return Ok(());
    }
    finish(hwnd, state, true)?;
    let initial = pending.text.as_ref().map_or("", TextAnnotation::content);
    let scale = state.canvas.borrow().viewport.scale * GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
    let ui = window::Window::new(
        hwnd,
        initial,
        &pending.font,
        pending.style,
        scale,
        pending.geometry,
    )?;
    let hidden = pending.index;
    let session = Rc::new(Session {
        pending: std::cell::RefCell::new(pending),
        ui,
    });
    *state.inline_text.borrow_mut() = Some(session.clone());
    state.canvas.borrow_mut().inline_text_hidden = hidden;
    let _ = InvalidateRect(Some(hwnd), None, false);
    let result = resize(hwnd, state, &session).and_then(|()| session.ui.show());
    if result.is_err() {
        state.inline_text.borrow_mut().take();
        state.canvas.borrow_mut().inline_text_hidden = None;
        state.canvas.borrow_mut().inline_callout = None;
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    result
}
unsafe fn resize(hwnd: HWND, state: &State, session: &Session) -> Result<()> {
    let (content, crlf) = session
        .ui
        .draft(true)
        .inspect_err(|_| session.ui.clear_layout())?;
    let (
        font,
        geometry,
        align_h,
        align_v,
        p_tip,
        p_curve,
        p_leader_color,
        p_point,
        p_style,
        p_index,
        refill,
    ) = {
        let p = session.pending.borrow();
        (
            p.font.clone(),
            p.geometry,
            p.align_h,
            p.align_v,
            p.tip,
            p.curve.clone(),
            p.leader_color,
            p.point,
            p.style,
            p.index,
            p.tool == crate::editor::Tool::MagicEraser && p.index.is_none(),
        )
    };
    let measure = TextAnnotation::restored(
        if content.is_empty() && geometry.is_none() {
            "M"
        } else {
            &content
        },
        font.family(),
        font.font_size(),
        font.bold(),
    )
    .ok_or_else(|| {
        session.ui.clear_layout();
        Error::new(E_INVALIDARG, "Invalid inline text")
    })?
    .with_geometry(geometry)
    .with_alignment(align_h, align_v);
    let measured = session.ui.measure(&measure, crlf)?;
    if p_tip.is_some() || p_leader_color.is_some() {
        let mut text = measure.clone();
        if let Some(tip) = p_tip {
            text = text
                .with_callout(tip)
                .and_then(|t| t.with_curve(&p_curve))
                .ok_or_else(|| Error::from(E_INVALIDARG))?;
        }
        if p_leader_color.is_some() {
            text = text
                .with_leader_color(p_leader_color)
                .ok_or_else(|| Error::from(E_INVALIDARG))?;
        }
        let callout_origin = {
            let canvas = state.canvas.borrow();
            p_index
                .and_then(|i| canvas.editor.elements().get(i))
                .map_or(p_point, |s| s.points[0])
        };
        state.canvas.borrow_mut().inline_callout = Some(
            crate::editor::Stroke::preview_text(callout_origin, measured, text, p_style)
                .map_err(super::edit_error)?,
        );
        let _ = InvalidateRect(Some(hwnd), None, false);
    } else {
        state.canvas.borrow_mut().inline_callout = None;
    }
    let (viewport, anchor) = {
        let canvas = state.canvas.borrow();
        let anchor = p_index
            .and_then(|i| canvas.editor.elements().get(i))
            .map_or(p_point, |stroke| {
                crate::rotation::rotate(
                    stroke.points[0],
                    crate::rotation::center(&stroke.points),
                    stroke.rotation,
                )
            });
        (canvas.viewport, anchor)
    };
    let dpi = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
    let scale = viewport.scale * dpi;
    // Free EDIT places text four physical pixels inside its popup. The
    // replacement's padding, however, is measured in document pixels.
    let inset = if refill {
        measure.padding() * scale - 4.
    } else {
        0.
    };
    let mut origin = POINT {
        x: ((anchor.x * viewport.scale + viewport.origin.x) * dpi + inset).round() as i32,
        y: ((anchor.y * viewport.scale + viewport.origin.y) * dpi + inset).round() as i32,
    };
    if !ClientToScreen(hwnd, &mut origin).as_bool() {
        return Err(Error::from_win32());
    }
    // Initially leave eight characters of blank width; content alone expands it afterward, while system EDIT scrolls extreme sizes/long text.
    let boxed = geometry.is_some();
    let initial = if !boxed && p_index.is_none() {
        font.font_size() * 8.0 + 8.0
    } else {
        0.0
    };
    let size = Point {
        x: (measured.x.max(initial) * scale + 2.0)
            .round()
            .clamp(if boxed { 3.0 } else { 24.0 }, 8192.0),
        y: (measured.y * scale + 2.0).clamp(20.0, 4096.0),
    };
    session.ui.place(origin, size)
}
pub(in crate::desktop) unsafe fn finish(hwnd: HWND, state: &State, commit: bool) -> Result<()> {
    // Move the session out first: reading controls, closing windows, and changing focus may reenter, so hold no RefCell borrow.
    let session = state.inline_text.borrow_mut().take();
    let Some(session) = session else {
        return Ok(());
    };
    // Let standard EDIT finish composition per its IME policy before reading the final value; the moved-out session cannot recursively commit.
    if session.ui.contains(GetFocus()) && state.lifetime.owns(hwnd) {
        let _ = SetFocus(Some(hwnd));
    }
    let (before_len, edited_index) = {
        let before_len = state
            .canvas
            .try_borrow()
            .map_or(0, |c| c.editor.elements().len());
        let edited_index = session.pending.borrow().index;
        (before_len, edited_index)
    };
    let result = if commit && state.lifetime.owns(hwnd) && !state.session_end.paused() {
        session.ui.text().and_then(|content| {
            let pending = session.pending.borrow();
            super::commit_content(state, &pending, &content)
        })
    } else {
        Ok(())
    };
    if let Err(error) = result {
        *state.inline_text.borrow_mut() = Some(session);
        return Err(error); // Do not disguise read/commit failure as success or lose drafts.
    }
    session.ui.hide();
    state.canvas.borrow_mut().inline_callout = None;
    state.canvas.borrow_mut().inline_text_hidden = None;
    drop(session);
    if state.lifetime.owns(hwnd) {
        desktop::hit_region::update(hwnd, state)?;
        let _ = InvalidateRect(Some(hwnd), None, false);
        if commit {
            let target_el = state.canvas.try_borrow().ok().and_then(|c| {
                let after_len = c.editor.elements().len();
                let rev = c.editor.revision();
                if after_len > before_len {
                    Some((after_len - 1, rev))
                } else {
                    edited_index.filter(|&i| i < after_len).map(|i| (i, rev))
                }
            });
            if let Some((idx, rev)) = target_el {
                desktop::pin_ai_spatial::note_created_element(state, idx, rev);
                desktop::pin_ai_spatial::observe_canvas_selection(hwnd, state, false);
            }
        }
    }
    Ok(())
}
fn report(result: Result<()>) -> bool {
    if let Err(error) = result {
        eprintln!("native-inline-text: {error}");
        true
    } else {
        false
    }
}
unsafe fn keeping_for_properties(state: &State, target: HWND) -> bool {
    if state.file_dialog.get() || desktop::tool_panel::popup::active(state) {
        return true;
    }
    let panel = state.tool_panel.get();
    !panel.is_invalid() && !target.is_invalid() && neuro_mini_ui::property_contains(panel, target)
}
pub(in crate::desktop) unsafe fn before_message(hwnd: HWND, state: &State, message: &MSG) -> bool {
    let session = state.inline_text.borrow().clone();
    let Some(session) = session else {
        return false;
    };
    if session.ui.forward_click(hwnd, message) {
        return true;
    }
    let outside = !session.ui.contains(message.hwnd);
    let click = matches!(
        message.message,
        WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_NCLBUTTONDOWN
            | WM_NCRBUTTONDOWN
    );
    if outside && click && keeping_for_properties(state, message.hwnd) {
        return false;
    }
    let save = message.message == WM_KEYDOWN
        && message.wParam.0 == 0x53
        && GetKeyState(VK_CONTROL.0 as i32) < 0;
    if outside && click || save {
        let failed = report(finish(hwnd, state, true));
        if save && !outside && !failed {
            // The original message targets an EDIT about to be destroyed; explicitly return save shortcuts to the host instead of an old handle.
            SendMessageW(hwnd, WM_KEYDOWN, Some(message.wParam), Some(message.lParam));
        }
        failed || save && !outside
    } else {
        false
    }
}
pub(in crate::desktop) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    let session = state.inline_text.borrow().clone()?;
    if msg == WM_MOUSEACTIVATE {
        let position = GetMessagePos();
        let point = POINT {
            x: position as i16 as i32,
            y: (position >> 16) as i16 as i32,
        };
        if session.ui.keyed_edit_point(point).is_some() {
            return Some(LRESULT(MA_NOACTIVATE as isize));
        }
    }
    if msg == messages::BLUR {
        if session.ui.matches(wp, lp) && !keeping_for_properties(state, GetFocus()) {
            report(finish(hwnd, state, true));
        }
        return Some(LRESULT(0));
    }
    if matches!(msg, messages::FINISH | messages::CHANGE | messages::CANCEL) {
        if session.ui.matches(wp, lp) {
            let result = if msg != messages::CHANGE {
                finish(hwnd, state, msg == messages::FINISH)
            } else {
                resize(hwnd, state, &session)
            };
            report(result);
        }
        return Some(LRESULT(0));
    }
    if msg == WM_KEYDOWN && wp.0 == VK_ESCAPE.0 as usize {
        // After draft failure, focus may already be back on the host; cancellation must not enter idle Esc's pin-deletion path.
        report(finish(hwnd, state, false));
        return Some(LRESULT(0));
    }
    if matches!(msg, WM_DESTROY | WM_NCDESTROY) {
        let retired = state.inline_text.borrow_mut().take();
        if let Ok(mut canvas) = state.canvas.try_borrow_mut() {
            canvas.inline_text_hidden = None;
        }
        drop(retired); // The host is being destroyed; neither repaint nor return focus to an HWND about to become invalid.
    } else if msg == desktop::tool_panel::EXECUTE && lp.0 == neuro_mini_ui::PROPERTY {
        return None;
    } else if matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_CONTEXTMENU
            | WM_KEYDOWN
            | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL
            | WM_CLOSE
            | WM_SIZE
            | WM_DPICHANGED
            | WM_HOTKEY
            | WM_COMMAND
            | desktop::tool_panel::EXECUTE
    ) {
        if report(finish(hwnd, state, true)) {
            return Some(LRESULT(0));
        }
    } else if msg == WM_WINDOWPOSCHANGING && lp.0 != 0 {
        let pos = &*(lp.0 as *const WINDOWPOS);
        if (!pos.flags.contains(SWP_NOMOVE | SWP_NOSIZE) || pos.flags.contains(SWP_HIDEWINDOW))
            && report(finish(hwnd, state, true))
        {
            return Some(LRESULT(0));
        }
    }
    None
}
