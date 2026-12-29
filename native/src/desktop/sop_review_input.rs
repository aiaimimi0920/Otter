//! Pointer and keyboard share command validation. Commit only on matching release, never on press.
use super::*;
use layout::{contains, crop, source_area, ROW};

unsafe fn changed(hwnd: HWND) {
    fields::sync(false);
    jobs::refresh(hwnd);
}
unsafe fn focus(hwnd: HWND, f: Focus) {
    let Some(edits) = update(|s| {
        s.focus = f;
        s.hover = None;
        s.edits
    }) else {
        return;
    };
    let _ = SetFocus(Some(match f {
        Focus::Field(i) => edits[i],
        _ => hwnd,
    }));
    redraw(hwnd);
}
unsafe fn tab(hwnd: HWND, back: bool) {
    let Some(next) = read(|s| {
        let mut order = vec![Focus::Field(0)];
        let buttons = |a: Action| s.enabled(Hit::Button(a)).then_some(Focus::Button(a));
        order.extend([Action::Undo, Action::Redo].into_iter().filter_map(buttons));
        order.push(Focus::List);
        order.extend(Action::TOP_BAR.into_iter().filter_map(buttons));
        if s.step().is_some() {
            order.extend([Focus::Field(1), Focus::Field(3), Focus::Field(2)]);
        }
        order.extend(Action::EXPORTS.into_iter().filter_map(buttons));
        let pos = order.iter().position(|f| *f == s.focus).unwrap_or(0);
        order[(pos + if back { order.len() - 1 } else { 1 }) % order.len()]
    }) else {
        return;
    };
    focus(hwnd, next);
    if next == Focus::List {
        update(ReviewState::reveal);
        jobs::refresh(hwnd);
    }
}

pub(super) unsafe fn translate(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN || GetKeyState(VK_MENU.0 as i32) < 0 {
        return false;
    }
    let Some((hwnd, active, busy, modal)) = read(|s| (s.hwnd, s.focus, s.work.is_some(), s.modal))
    else {
        return false;
    };
    if modal || (msg.hwnd != hwnd && !IsChild(hwnd, msg.hwnd).as_bool()) {
        return false;
    }
    let key = VIRTUAL_KEY(msg.wParam.0 as u16);
    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
    let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
    let repeat = msg.lParam.0 & (1 << 30) != 0;
    if !busy && read(|s| s.reader.is_some()) == Some(true) {
        return reader::key(hwnd, key, repeat);
    }
    if key == VK_ESCAPE {
        if repeat {
            return true;
        }
        if busy {
            jobs::cancel(hwnd);
        } else if update(|s| s.press.take().is_some() || std::mem::take(&mut s.mask)) == Some(true)
        {
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            redraw(hwnd);
        } else if msg.hwnd != hwnd {
            focus(hwnd, Focus::List);
        } else if read(|s| s.history.exported && !s.transfer.pending()) == Some(true) {
            // Only explicit close may discard the last unexported working copy.
            close(hwnd);
        }
        return true;
    }
    if busy {
        return false;
    }
    // A key cannot change the step or transform underneath an in-progress mask or drag.
    if read(|s| s.press.is_some()) == Some(true) {
        return msg.hwnd == hwnd;
    }
    if key == VK_TAB && !ctrl {
        tab(hwnd, shift);
        return true;
    }
    if ctrl && !shift && key == VK_E {
        if !repeat {
            perform(hwnd, Action::OpenInPin);
        }
        return true;
    }
    if active == Focus::Field(3) && key == VK_RETURN {
        focus(hwnd, Focus::List);
        return true;
    }
    if msg.hwnd != hwnd {
        return false;
    }
    if matches!(
        key,
        VK_0 | VK_NUMPAD0 | VK_OEM_MINUS | VK_SUBTRACT | VK_OEM_PLUS | VK_ADD
    ) {
        update(|s| {
            if matches!(key, VK_0 | VK_NUMPAD0) {
                s.inspection = Default::default();
            } else {
                let r = s.layout.stage;
                let center = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
                let steps = if matches!(key, VK_OEM_MINUS | VK_SUBTRACT) {
                    -1.
                } else {
                    1.
                };
                s.inspect(center, steps, (0., 0.));
            }
        });
        redraw(hwnd);
        return true;
    }
    if ctrl && (key == VK_Z || key == VK_Y) {
        perform(
            hwnd,
            if key == VK_Z && !shift {
                Action::Undo
            } else {
                Action::Redo
            },
        );
        return true;
    }
    if active == Focus::List
        && matches!(key, VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT)
    {
        update(|s| {
            let i = s.selected;
            let last = s.doc.steps.len().saturating_sub(1);
            let page = ((s.layout.list.bottom - s.layout.list.top) / ROW).floor() as usize;
            let to = match key {
                VK_UP => i.saturating_sub(1),
                VK_DOWN => i + 1,
                VK_HOME => 0,
                VK_END => last,
                VK_PRIOR => i.saturating_sub(page),
                _ => i + page,
            }
            .min(last);
            if ctrl {
                s.reorder(i, to);
            } else {
                s.select(to);
            }
        });
        changed(hwnd);
        return true;
    }
    let action = match (key, active) {
        (VK_SPACE | VK_RETURN, Focus::Button(a)) => a,
        (VK_DELETE, Focus::List) => Action::DeleteStep,
        _ => return false,
    };
    if !repeat {
        perform(hwnd, action);
    }
    true
}

unsafe fn perform(hwnd: HWND, a: Action) {
    if read(|s| s.enabled(Hit::Button(a))) != Some(true) {
        return;
    }
    match a {
        Action::DeepEdit => transfer::start_link(hwnd),
        Action::OpenInPin => {
            if update(|s| {
                s.pending_pin = s.preview.pin.clone();
                s.pending_pin.is_some()
            }) == Some(true)
                && PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0)).is_err()
            {
                update(|s| s.pending_pin = None);
                pin_result(false);
            }
        }
        Action::Mask => {
            update(|s| {
                s.mask = !s.mask;
                s.status = None;
            });
            redraw(hwnd);
        }
        Action::PreviewGuide => jobs::preview(hwnd, Action::ExportLongPng),
        Action::PreviewInline => jobs::preview(hwnd, Action::ExportInlinePng),
        Action::ExportLongPng
        | Action::ExportInlinePng
        | Action::ExportHtml
        | Action::ExportMarkdown
        | Action::ExportPrint => jobs::export(hwnd, a),
        _ => {
            update(|s| s.edit(a));
            changed(hwnd);
        }
    }
}

unsafe fn stage(hwnd: HWND, press: Press, p: Pos) {
    let Some((mask, src, dst, clip)) = read(|s| {
        Some((
            s.mask,
            crop(s.step()?),
            s.stage_image()?,
            layout::inset(s.layout.stage, 8.),
        ))
    })
    .flatten() else {
        return;
    };
    if press.panning || !contains(clip, press.start) || (!mask && !contains(clip, p)) {
        return;
    }
    // A mask released beyond the preview must never black out invisible pixels.
    let p = (
        p.0.clamp(clip.left, clip.right),
        p.1.clamp(clip.top, clip.bottom),
    );
    let Some(area) = source_area(src, dst, press.start, p) else {
        return;
    };
    let (dx, dy) = ((p.0 - press.start.0).abs(), (p.1 - press.start.1).abs());
    let tap = dx < 3. && dy < 3. && contains(dst, p);
    // The first half of a double click must not move the very badge being edited.
    if !mask && tap && fields::badge_hit(press.start) {
        return;
    }
    if mask && (tap || (dx >= 3. && dy >= 3.)) {
        update(|s| s.edit_mask(area, tap));
        changed(hwnd);
    } else if !mask && tap {
        update(|s| {
            // The visible copy of an imported picture has no previous highlight.
            let control = s.step().filter(|st| !st.marked).and_then(|_| {
                let image = &s.preview.pin.as_ref()?.image;
                let r = otter_core::sop_document::visual_control(
                    &image.pixels,
                    (image.width, image.height),
                    (area.x - src.x, area.y - src.y),
                )?;
                Some(SopRect {
                    x: src.x + r.x,
                    y: src.y + r.y,
                    ..r
                })
            });
            s.relocate(area.x, area.y, control);
        });
        changed(hwnd);
    } else if !mask && dx >= 4. && dy >= 4. {
        update(|s| {
            let pt = (area.x + area.width / 2, area.y + area.height / 2);
            if otter_core::sop_document::focus_control(s.step().unwrap().frame_size, pt, Some(area))
                .is_some()
            {
                s.relocate(pt.0, pt.1, Some(area));
            } else {
                s.status = Some("sop-review-box-limit");
            }
        });
        changed(hwnd);
    }
}

unsafe fn release(hwnd: HWND, press: Press, p: Pos, hit: Option<Hit>) {
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if read(|s| s.enabled(press.hit)) != Some(true) {
        return;
    }
    match (press.hit, hit) {
        (Hit::Button(a), Some(h)) if h == press.hit => perform(hwnd, a),
        (Hit::Arrow(i, a), Some(h)) if h == press.hit => {
            update(|s| s.reorder(i, if a == Action::MoveUp { i - 1 } else { i + 1 }));
            changed(hwnd);
        }
        (Hit::Row(from), Some(Hit::Row(to) | Hit::Arrow(to, _))) => {
            update(|s| {
                if from == to {
                    s.select(to)
                } else {
                    s.reorder(from, to)
                }
            });
            changed(hwnd);
        }
        (Hit::Stage, _) => stage(hwnd, press, p),
        _ => {}
    }
    redraw(hwnd);
}

pub(super) unsafe fn pointer(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    if read(|s| s.reader.is_some()) == Some(true) {
        reader::pointer(hwnd, msg, wp, lp);
        return;
    }
    if matches!(msg, WM_CAPTURECHANGED | WM_CANCELMODE | WM_MOUSELEAVE) {
        update(|s| {
            s.hover = None;
            if msg != WM_MOUSELEAVE {
                s.press = None;
            }
        });
        if msg == WM_CANCELMODE && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        redraw(hwnd);
        return;
    }
    let Some((l, busy)) = read(|s| (s.layout, s.busy())) else {
        return;
    };
    if busy {
        return;
    }
    let mut pt = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if msg == WM_MOUSEWHEEL {
        let _ = ScreenToClient(hwnd, &mut pt);
    }
    let p = (pt.x as f32 * 96. / l.dpi, pt.y as f32 * 96. / l.dpi);
    let hit = read(|s| l.hit(p, s.doc.steps.len(), s.scroll)).flatten();
    match msg {
        WM_MOUSEWHEEL if hit == Some(Hit::Stage) => {
            update(|s| {
                if s.press.is_none()
                    && contains(layout::inset(l.stage, 8.), p)
                    && s.stage_image().is_some_and(|r| contains(r, p))
                {
                    s.inspect(p, (wp.0 >> 16) as i16 as f32 / 120., (0., 0.));
                }
            });
            redraw(hwnd);
        }
        WM_MOUSEWHEEL if contains(l.list, p) => {
            update(|s| {
                if s.press.is_some() {
                    return;
                }
                let delta = (wp.0 >> 16) as i16 as f32;
                s.scroll =
                    (s.scroll - delta * ROW / 120.).clamp(0., l.max_scroll(s.doc.steps.len()));
                s.hover = l.hit(p, s.doc.steps.len(), s.scroll);
            });
            jobs::refresh(hwnd);
        }
        WM_LBUTTONDBLCLK if fields::inline_number(hwnd, p, hit) => return,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let Some(h) = hit else {
                return;
            };
            if read(|s| {
                s.enabled(h)
                    && (h != Hit::Stage
                        || (contains(layout::inset(l.stage, 8.), p)
                            && s.stage_image().is_some_and(|r| contains(r, p))))
            }) != Some(true)
            {
                return;
            }
            focus(
                hwnd,
                match h {
                    Hit::Button(a) => Focus::Button(a),
                    _ => Focus::List,
                },
            );
            update(|s| {
                let offset = l
                    .thumb(s.doc.steps.len(), s.scroll)
                    .map_or(0., |r| p.1 - r.top);
                s.press = Some(Press {
                    hit: h,
                    start: p,
                    end: p,
                    offset,
                    panning: false,
                });
                s.hover = hit;
            });
            SetCapture(hwnd);
            redraw(hwnd);
        }
        WM_LBUTTONUP => {
            if let Some(press) = update(|s| s.press.take()).flatten() {
                release(hwnd, press, p, hit);
            }
        }
        WM_MOUSEMOVE => {
            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                ..Default::default()
            });
            let drag = update(|s| {
                let changed = s.hover != hit;
                s.hover = hit;
                if let Some(press) = s.press.as_mut() {
                    let last = press.end;
                    press.end = p;
                    if press.hit == Hit::Thumb {
                        s.scroll = l.drag_scroll(s.doc.steps.len(), press.offset, p.1);
                        return 2;
                    }
                    if press.hit == Hit::Stage && (s.mask || s.inspection.scale() <= 1.) {
                        return 1;
                    }
                    if press.hit == Hit::Stage && s.inspection.scale() > 1. {
                        let from = if press.panning { last } else { press.start };
                        let delta = (p.0 - from.0, p.1 - from.1);
                        if press.panning || delta.0.abs().max(delta.1.abs()) >= 4. {
                            press.panning = true;
                            s.inspect(p, 0., delta);
                            return 3;
                        }
                    }
                }
                u8::from(changed)
            });
            if drag == Some(2) {
                jobs::refresh(hwnd);
            } else if matches!(drag, Some(1 | 3)) {
                redraw(hwnd);
            }
            if drag == Some(3)
                || (hit == Some(Hit::Stage)
                    && contains(layout::inset(l.stage, 8.), p)
                    && read(|s| s.stage_image().is_some_and(|r| contains(r, p))) == Some(true))
            {
                if let Ok(c) = LoadCursorW(
                    None,
                    if drag == Some(3) {
                        IDC_SIZEALL
                    } else {
                        IDC_CROSS
                    },
                ) {
                    SetCursor(Some(c));
                }
            }
        }
        _ => {}
    }
}
