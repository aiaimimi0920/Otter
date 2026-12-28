//! Native edit controls keep IME, selection and multiline clipboard behavior on the review surface.
use super::*;
use crate::desktop::pin_layer_tree_paint::gdi_rgb;
use windows::Win32::UI::Controls::{EM_EMPTYUNDOBUFFER, EM_SETLIMITTEXT, EM_SETREADONLY};

const BASE: usize = 201;
pub(super) unsafe fn create(hwnd: HWND, instance: HINSTANCE) -> Result<[HWND; 4]> {
    let mut edits = [HWND::default(); 4];
    for (i, edit) in edits.iter_mut().enumerate() {
        let flags = if i == 2 {
            ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL
        } else if i == 3 {
            ES_NUMBER | ES_CENTER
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
        let limit = match i {
            2 => model::NOTE_LIMIT,
            3 => 2,
            _ => 2048,
        };
        SendMessageW(*edit, EM_SETLIMITTEXT, Some(WPARAM(limit)), None);
    }
    Ok(edits)
}

pub(super) unsafe fn colors(wp: WPARAM) -> LRESULT {
    let dc = HDC(wp.0 as *mut _);
    let c = crate::desktop::strip_theme::current().colors();
    let bg = gdi_rgb(c.field);
    SetBkColor(dc, bg);
    SetTextColor(dc, gdi_rgb(c.text));
    SetDCBrushColor(dc, bg);
    LRESULT(GetStockObject(DC_BRUSH).0 as isize)
}

/// WM_PRINT on a framed window can offset children by the *non-client* border even for
/// a client-only bitmap. Use the actual EDIT origins relative to the Direct2D client area.
pub(super) unsafe fn print_client(hwnd: HWND, dc: HDC) {
    let Some(edits) = read(|s| s.reader.is_none().then_some(s.edits)).flatten() else {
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
        let reader_drag = s.reader.as_mut().is_some_and(|v| v.resize(layout));
        s.reveal();
        s.hover = None;
        (s.edits, resize, s.press.take().is_some() || reader_drag)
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

pub(super) fn badge_hit(p: Pos) -> bool {
    read(|s| {
        let step = s.step()?;
        if !step.marked || s.mask {
            return None;
        }
        let dst = s.stage_image()?;
        let src = export::viewport(step);
        let pt = (
            step.click_pt.0.checked_sub(src.x)?,
            step.click_pt.1.checked_sub(src.y)?,
        );
        let control = step.control_box.and_then(|r| {
            Some(SopRect {
                x: r.x.checked_sub(src.x)?,
                y: r.y.checked_sub(src.y)?,
                ..r
            })
        });
        let b = otter_core::sop_document::badge_bounds((src.width, src.height), pt, control)?;
        let sx = (dst.right - dst.left) / src.width as f32;
        let sy = (dst.bottom - dst.top) / src.height as f32;
        let dx = p.0 - dst.left - (b.x as f32 + b.width as f32 / 2.) * sx;
        let dy = p.1 - dst.top - (b.y as f32 + b.height as f32 / 2.) * sy;
        Some(
            dx.abs() <= (b.width as f32 * sx / 2.).max(6.)
                && dy.abs() <= (b.height as f32 * sy / 2.).max(6.),
        )
    })
    .flatten()
        == Some(true)
}

/// Reuse the real numeric EDIT so keyboard, paste and undo have one owner.
pub(super) unsafe fn inline_number(hwnd: HWND, p: Pos, hit: Option<Hit>) -> bool {
    let Some((l, scroll, edit)) = read(|s| (s.layout, s.scroll, s.edits[3])) else {
        return false;
    };
    let (x, y) = match hit {
        Some(Hit::Row(i)) if p.0 < l.row(i, scroll).left + 33. => {
            update(|s| s.select(i));
            sync(false);
            let row = l.row(i, scroll);
            (
                row.left + 17.,
                ((row.top + row.bottom) / 2.).clamp(p.1 - 8., p.1 + 8.),
            )
        }
        Some(Hit::Stage) if badge_hit(p) => p,
        _ => return false,
    };
    let px = |v: f32| (v * l.dpi / 96.).round() as i32;
    let _ = MoveWindow(
        edit,
        px((x - 21.).clamp(0., (l.w - 42.).max(0.))),
        px((y - 11.).max(0.)),
        px(42.),
        px(22.),
        true,
    );
    let _ = SetFocus(Some(edit));
    jobs::refresh(hwnd);
    true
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
            if i == 3 {
                jobs::refresh(hwnd);
            }
        }
        EN_SETFOCUS => {
            update(|s| {
                s.focus = Focus::Field(i);
                s.mask = false;
                s.hover = None;
            });
            if i == 3 {
                let _ = PostMessageW(
                    Some(edit),
                    windows::Win32::UI::Controls::EM_SETSEL,
                    WPARAM(0),
                    LPARAM(-1),
                );
            }
        }
        EN_KILLFOCUS => {
            update(|s| s.history.editing = None);
            if i == 3 {
                if let Some(l) = read(|s| s.layout) {
                    let r = l.fields[3];
                    let px = |v: f32| (v * l.dpi / 96.).round() as i32;
                    let _ = MoveWindow(
                        edit,
                        px(r.left + 9.),
                        px(r.top + 7.),
                        px(r.right - 9.) - px(r.left + 9.),
                        px(r.bottom - 6.) - px(r.top + 7.),
                        true,
                    );
                }
                sync(false);
            }
        }
        EN_MAXTEXT => {
            update(|s| s.status = Some("sop-review-field-limit"));
        }
        _ => return,
    }
    redraw(hwnd);
}

/// Never overwrite the active draft on a resize, background tick, or hover.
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
                step.map(|t| t.number(s.selected).to_string())
                    .unwrap_or_default(),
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
