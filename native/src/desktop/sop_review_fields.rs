//! Native edit controls keep IME, selection and multiline clipboard behavior on the review surface.
use super::*;
use crate::desktop::pin_layer_tree_paint::gdi_rgb;
use windows::Win32::UI::Controls::{EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT, EM_SETREADONLY};

const BASE: usize = 201;
pub(super) unsafe fn create(hwnd: HWND, instance: HINSTANCE) -> Result<[HWND; 3]> {
    let mut edits = [HWND::default(); 3];
    for (i, edit) in edits.iter_mut().enumerate() {
        let flags = if i == 2 {
            ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL
        } else {
            ES_AUTOHSCROLL
        };
        *edit = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(flags as u32),
            0,
            0,
            1,
            1,
            Some(hwnd),
            Some(HMENU((BASE + i) as *mut _)),
            Some(instance),
            None,
        )?;
        let limit = if i == 2 { model::NOTE_LIMIT } else { 2048 };
        SendMessageW(*edit, EM_SETLIMITTEXT, Some(WPARAM(limit)), None);
    }
    Ok(edits)
}

pub(super) unsafe fn colors(wp: WPARAM) -> LRESULT {
    let dc = HDC(wp.0 as *mut _);
    let bg = gdi_rgb(paint::CONTROL);
    SetBkColor(dc, bg);
    SetTextColor(dc, gdi_rgb(paint::TEXT));
    SetDCBrushColor(dc, bg);
    LRESULT(GetStockObject(DC_BRUSH).0 as isize)
}

/// WM_PRINT on a framed window can offset children by the *non-client* border even for
/// a client-only bitmap. Use the actual EDIT origins relative to the Direct2D client area.
pub(super) unsafe fn print_client(hwnd: HWND, dc: HDC) {
    let Some(edits) = read(|s| s.edits) else {
        return;
    };
    for edit in edits {
        let mut rc = RECT::default();
        let mut pt = POINT::default();
        if GetClientRect(edit, &mut rc).is_err()
            || !ClientToScreen(edit, &mut pt).as_bool()
            || !ScreenToClient(hwnd, &mut pt).as_bool()
        {
            continue;
        }
        let saved = SaveDC(dc);
        if saved == 0 {
            continue;
        }
        if SetViewportOrgEx(dc, pt.x, pt.y, None).as_bool() {
            let _ = IntersectClipRect(dc, 0, 0, rc.right, rc.bottom);
            SendMessageW(
                edit,
                WM_PRINT,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize)),
            );
        }
        let _ = RestoreDC(dc, saved);
    }
}

pub(super) unsafe fn resize(hwnd: HWND) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    let layout = Layout::new(rc.right, rc.bottom, GetDpiForWindow(hwnd));
    let Some((edits, change_font, dragging)) = update(|s| {
        let resize = s.font.is_invalid() || s.layout.dpi != layout.dpi;
        if resize || s.layout.w != layout.w || s.layout.h != layout.h {
            s.inspection = Default::default();
        }
        s.layout = layout;
        s.reveal();
        s.hover = None;
        (s.edits, resize, s.press.take().is_some())
    }) else {
        return;
    };
    if dragging && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    let px = |v: f32| (v * layout.dpi / 96.).round() as i32;
    if change_font {
        let font = CreateFontW(
            -px(14.).max(8),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        );
        if !font.is_invalid() {
            for edit in edits {
                SendMessageW(
                    edit,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(0)),
                );
            }
            let old = update(|s| std::mem::replace(&mut s.font, font)).unwrap_or(font);
            if !old.is_invalid() {
                let _ = DeleteObject(old.into());
            }
        }
    }
    for (edit, r) in edits.into_iter().zip(layout.fields) {
        let _ = MoveWindow(
            edit,
            px(r.left + 9.),
            px(r.top + 7.),
            px(r.right - 9.) - px(r.left + 9.),
            px(r.bottom - 6.) - px(r.top + 7.),
            true,
        );
    }
    jobs::refresh(hwnd);
}

pub(super) unsafe fn get(edit: HWND) -> String {
    let len = GetWindowTextLengthW(edit).clamp(0, model::NOTE_LIMIT as i32);
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(edit, &mut buf);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}
pub(super) unsafe fn command(hwnd: HWND, wp: WPARAM, lp: LPARAM) {
    if SYNCING.get() {
        return;
    }
    let i = (wp.0 & 0xffff).wrapping_sub(BASE);
    let Some(edit) = read(|s| s.edits.get(i).copied()).flatten() else {
        return;
    };
    if lp.0 != edit.0 as isize {
        return;
    }
    match ((wp.0 >> 16) & 0xffff) as u32 {
        EN_CHANGE => {
            let value = get(edit);
            update(|s| s.change_field(i, value));
        }
        EN_SETFOCUS => {
            update(|s| {
                s.focus = Focus::Field(i);
                s.mask = false;
                s.hover = None;
            });
        }
        EN_KILLFOCUS => {
            update(|s| s.history.editing = None);
        }
        EN_MAXTEXT => {
            update(|s| s.status = Some("sop-review-field-limit"));
        }
        _ => return,
    }
    redraw(hwnd);
}

/// Never overwrite the active draft on a resize, background tick, or hover. Clearing undo after
/// a redact also prevents native Ctrl+Z from restoring a prior cleartext value in a reused EDIT.
pub(super) unsafe fn sync(reset: bool) {
    let Some((edits, values, empty, locked, switched)) = update(|s| {
        let id = s.step().map(|step| step.id);
        let switched = std::mem::replace(&mut s.field_step, id) != id;
        let step = s.step();
        (
            s.edits,
            [
                s.doc.title.clone(),
                step.map(|t| t.title.clone()).unwrap_or_default(),
                step.map(|t| t.note.clone()).unwrap_or_default(),
            ],
            step.is_none(),
            s.work.is_some(),
            switched,
        )
    }) else {
        return;
    };
    SYNCING.set(true);
    for (i, (edit, value)) in edits.into_iter().zip(values).enumerate() {
        // Identical text (especially two empty notes) must not share native undo across steps.
        if reset || (i != 0 && switched) || get(edit) != value {
            let _ = SetWindowTextW(edit, &HSTRING::from(value.replace('\n', "\r\n")));
            SendMessageW(edit, EM_EMPTYUNDOBUFFER, None, None);
        }
        let _ = EnableWindow(edit, i == 0 || !empty);
        SendMessageW(edit, EM_SETREADONLY, Some(WPARAM(locked as usize)), None);
    }
    SYNCING.set(false);
}
