//! Win32 window procedures (`panel_proc` and `inline_edit_proc`) for the Alt+E Bottom AI Panel.
use super::PanelRoute;
use crate::desktop::chrome_skin as skin;
use crate::desktop::{
    pin_ai_spatial::{
        model::TaskStatus,
        panel_layout::{
            compute_layout, hit_test, primary_slot, tooltip_for_hit, HitPart, PrimarySlot,
            MAX_VISIBLE_TASKS,
        },
        panel_paint::{paint_panel, PaintState},
    },
    pin_layer_tree_paint::gdi_rgb,
    State,
};
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, GetStockObject, InvalidateRect, SetBkColor, SetDCBrushColor,
    SetTextColor, DC_BRUSH, HBRUSH, HDC, PAINTSTRUCT,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
    VK_RETURN,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetClientRect, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    PostMessageW, SetWindowLongPtrW, EN_CHANGE, GWLP_USERDATA, MA_NOACTIVATE, WM_CANCELMODE,
    WM_CAPTURECHANGED, WM_CHAR, WM_COMMAND, WM_CTLCOLOREDIT, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY,
    WM_PAINT, WM_SHOWWINDOW,
};

pub(super) unsafe extern "system" fn inline_edit_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    ref_data: usize,
) -> LRESULT {
    let parent = HWND(ref_data as *mut core::ffi::c_void);
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(inline_edit_proc), 1);
        }
        WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize => {
            let _ = PostMessageW(
                Some(parent),
                crate::desktop::pin_ai_spatial::WM_AI_INLINE_COMMIT,
                WPARAM(1),
                LPARAM(0),
            );
            return LRESULT(0);
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            let _ = PostMessageW(
                Some(parent),
                crate::desktop::pin_ai_spatial::WM_AI_INLINE_COMMIT,
                WPARAM(0),
                LPARAM(0),
            );
            return LRESULT(0);
        }
        WM_CHAR if matches!(wp.0, 0x0d | 0x1b) => {
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(super) unsafe extern "system" fn panel_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const PanelRoute;
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if !ptr.is_null() {
            (*ptr).hwnd.set(HWND::default());
            drop(Rc::from_raw(ptr));
        }
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Some(route) = ptr.as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let owner = route.owner.get();
    let owner_state = (!owner.is_invalid() && crate::desktop::host_lifetime::owns(owner))
        .then(|| (GetWindowLongPtrW(owner, GWLP_USERDATA) as *const State).as_ref())
        .flatten();

    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLOREDIT => {
            let hdc = HDC(wp.0 as *mut core::ffi::c_void);
            let bg = gdi_rgb(skin::field());
            SetTextColor(hdc, gdi_rgb(skin::text()));
            SetBkColor(hdc, bg);
            SetDCBrushColor(hdc, bg);
            LRESULT(GetStockObject(DC_BRUSH).0 as isize)
        }
        WM_COMMAND => {
            if ((wp.0 >> 16) & 0xffff) as u32 == EN_CHANGE {
                let has = GetWindowTextLengthW(route.inline_edit.get()) > 0;
                if route.editing_has_text.replace(has) != has {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                if let Some(st) = owner_state {
                    let edit = route.inline_edit.get();
                    let len = GetWindowTextLengthW(edit).max(0) as usize;
                    let mut buf = vec![0u16; len + 1];
                    let n = GetWindowTextW(edit, &mut buf) as usize;
                    let text = String::from_utf16_lossy(&buf[..n]);
                    if let Ok(mut s) = st.pin_ai_spatial.try_borrow_mut() {
                        if let Some(eid) = s.editing_task_id {
                            if let Some(t) = s.tasks.iter_mut().find(|t| t.id == eid) {
                                t.prompt = zeroize::Zeroizing::new(text);
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            if let Some(st) = owner_state {
                if let Ok(s) = st.pin_ai_spatial.try_borrow() {
                    let dpi = GetDpiForWindow(hwnd).max(96);
                    let slot =
                        primary_slot(s.batch_mode, s.extra_expand, s.review.is_some(), &s.tasks);
                    let layout = compute_layout(
                        rc.right - rc.left,
                        &s.tasks,
                        s.editing_task_id,
                        s.extra_expand,
                        s.review.is_some(),
                        slot,
                        s.scroll_index,
                        dpi,
                    );
                    let mask_hint = s.tasks.iter().any(|t| {
                        // Retry dispatches a single failed row, even in batch mode.
                        let sending = t.status == TaskStatus::Failed
                            || if s.batch_mode {
                                matches!(slot, PrimarySlot::SendAll { .. })
                                    && t.status == TaskStatus::Queued
                            } else {
                                s.editing_task_id == Some(t.id)
                            };
                        sending && (st.force_redaction() || t.references.iter().any(|r| r.private))
                    });
                    let pstate = PaintState {
                        mask_hint,
                        auto_hint: s.auto_hint,
                        editor_on_pin: s.editor_on_pin,
                        polish_enabled: s.polish_enabled,
                        batch_mode: s.batch_mode,
                        extra_expand: s.extra_expand,
                        slot,
                        tasks: &s.tasks,
                        scroll_index: s.scroll_index,
                        editing_id: s.editing_task_id,
                        editing_has_text: route.editing_has_text.get(),
                        hover: route.hover.get(),
                        pressed: route.pressed.get().map(|(p, _)| p),
                    };
                    route
                        .mask_hint_drawn
                        .set(paint_panel(hdc, rc, &layout, &pstate, dpi));
                }
            } else {
                SetDCBrushColor(hdc, gdi_rgb(skin::panel()));
                FillRect(hdc, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let Some(st) = owner_state else {
                return LRESULT(0);
            };
            let pt = POINT {
                x: lp.0 as i16 as i32,
                y: (lp.0 >> 16) as i16 as i32,
            };
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let (hit, slot, tip) = st
                .pin_ai_spatial
                .try_borrow()
                .ok()
                .map(|s| {
                    let dpi = GetDpiForWindow(hwnd).max(96);
                    let slot =
                        primary_slot(s.batch_mode, s.extra_expand, s.review.is_some(), &s.tasks);
                    let layout = compute_layout(
                        rc.right,
                        &s.tasks,
                        s.editing_task_id,
                        s.extra_expand,
                        s.review.is_some(),
                        slot,
                        s.scroll_index,
                        dpi,
                    );
                    let hit = hit_test(&layout, pt);
                    let tip = hit
                        .filter(|_| msg != WM_MOUSEMOVE || route.hover.get() != hit)
                        .and_then(|part| match part {
                            HitPart::TaskRetry(id) => s
                                .tasks
                                .iter()
                                .find(|t| t.id == id)
                                .and_then(|t| t.failure_reason())
                                .map(|reason| {
                                    format!(
                                        "{} · {reason}",
                                        crate::ui_text::text("pin-ai-task-retry")
                                    )
                                }),
                            HitPart::TaskCommitEdit(_) if s.batch_mode => {
                                Some(crate::ui_text::text("pin-ai-queue").to_owned())
                            }
                            HitPart::TaskPrompt(id) => {
                                s.tasks.iter().find(|t| t.id == id).and_then(|t| {
                                    if t.is_review() {
                                        tooltip_for_hit(
                                            HitPart::TaskApprove(id, !t.is_approved()),
                                            slot,
                                        )
                                    } else if t.editable() {
                                        tooltip_for_hit(part, slot)
                                    } else {
                                        None
                                    }
                                })
                            }
                            HitPart::TaskDelete(id)
                                if s.tasks
                                    .iter()
                                    .any(|t| t.id == id && t.status == TaskStatus::Running) =>
                            {
                                Some(crate::ui_text::text("pin-ai-task-cancel").to_owned())
                            }
                            _ => tooltip_for_hit(part, slot),
                        });
                    (hit, slot, tip)
                })
                .unwrap_or((None, PrimarySlot::Hidden, None));
            let changed = route.hover.replace(hit) != hit;
            let action = hit
                .filter(|p| match p {
                    HitPart::Primary => slot.enabled(),
                    HitPart::TaskCommitEdit(_) => route.editing_has_text.get(),
                    _ => true,
                })
                .map(|p| (p, slot));
            if changed {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            if changed || msg != WM_MOUSEMOVE {
                route.tooltip.show(if msg == WM_LBUTTONDOWN {
                    None
                } else {
                    tip.as_deref()
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            if msg == WM_LBUTTONDOWN && action.is_some() {
                route.pressed.set(action);
                let _ = SetCapture(hwnd);
            } else if msg == WM_LBUTTONUP {
                let pressed = route.pressed.take();
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                    // Compare the task ID and primary mode, not just the slot index:
                    // the queue can finish, scroll or become a review during capture.
                    if let Some((part, _)) = action.filter(|v| Some(*v) == pressed) {
                        crate::desktop::pin_ai_spatial::handle_panel_click(owner, st, part);
                    }
                }
            } else if route.pressed.get().is_some() && route.pressed.get() != action {
                route.pressed.set(None);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_SHOWWINDOW if wp.0 == 0 => {
            route.pressed.set(None);
            route.hover.set(None);
            route.tooltip.show(None);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_MOUSELEAVE | WM_CANCELMODE | WM_CAPTURECHANGED => {
            if msg != WM_CAPTURECHANGED {
                route.tooltip.show(None);
                route.hover.set(None);
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            route.pressed.set(None);
            let _ = InvalidateRect(Some(hwnd), None, false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(st) = owner_state {
                let delta = ((wp.0 >> 16) as i16) as i32;
                let mut changed = false;
                if let Ok(mut s) = st.pin_ai_spatial.try_borrow_mut() {
                    let max_s = s.tasks.len().saturating_sub(MAX_VISIBLE_TASKS);
                    let next = if delta < 0 {
                        (s.scroll_index + 1).min(max_s)
                    } else {
                        s.scroll_index.saturating_sub(1)
                    };
                    if next != s.scroll_index {
                        s.scroll_index = next;
                        changed = true;
                    }
                }
                if changed {
                    route.hover.set(None);
                    route.tooltip.show(None);
                    crate::desktop::pin_ai_spatial::refresh_ui(owner, st);
                }
            }
            LRESULT(0)
        }
        crate::desktop::pin_ai_spatial::WM_AI_INLINE_COMMIT => {
            if !owner.is_invalid() {
                let _ = PostMessageW(
                    Some(owner),
                    crate::desktop::pin_ai_spatial::WM_AI_INLINE_COMMIT,
                    wp,
                    LPARAM(0),
                );
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
