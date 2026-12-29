//! Timeline waveform painting, speed/cut segment blocks, preview labels,
//! and pointer-to-trim mapping.
use super::*;
use otter_core::record_timeline_edits::SegmentOp;

pub(in crate::desktop::record_entry::export_dialog) fn preview_tag(
    focus: ScrubFocus,
    span: [u32; 2],
    duration: u32,
) -> String {
    let ms = preview_ms(focus, span);
    format!("{} / {}", format_timecode(ms), format_timecode(duration))
}

unsafe fn draw_segment_block(
    bar: HWND,
    dc: HDC,
    rc: RECT,
    op: SegmentOp,
    selected: bool,
    font: LRESULT,
) {
    use neuro_mini_ui::theme::Feedback;
    let t = crate::desktop::strip_theme::current();
    let c = t.colors();
    let text_rgb = if op == SegmentOp::Cut {
        Feedback::Danger.ink(t)
    } else {
        c.accent
    };
    let border = if selected { c.text } else { text_rgb };
    let fill = modal_shell::aa::mix(c.panel, text_rgb, if selected { 14 } else { 7 }, 100);
    super::layout::draw_clip(dc, bar, rc, fill, border, selected);
    if rc.right - rc.left >= modal_shell::px(bar, 14) {
        if font.0 != 0 {
            SelectObject(dc, HGDIOBJ(font.0 as _));
        }
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, modal_shell::bgr(text_rgb));
        let badge = if op == SegmentOp::Cut && rc.right - rc.left >= modal_shell::px(bar, 36) {
            ui_text::text("record-seg-cut")
        } else {
            op.badge()
        };
        let mut wide: Vec<u16> = badge.encode_utf16().collect();
        let mut text_rc = rc;
        DrawTextW(
            dc,
            &mut wide,
            &mut text_rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
}

pub(in crate::desktop::record_entry::export_dialog) unsafe fn paint_timeline(
    bar: HWND,
    out_dc: HDC,
    dialog: HWND,
    s: &State,
) {
    let axis = seek::Axis::new(bar, s.preview.duration);
    let rc = axis.rail(bar);
    let _ = neuro_mini_ui::paint_batch::control(out_dc, axis.bounds, |dc| {
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        let c = crate::desktop::strip_theme::current().colors();
        SetDCBrushColor(dc, modal_shell::bgr(c.panel));
        FillRect(dc, &axis.bounds, brush);
        let pad = axis.left - rc.left;
        let cy = (rc.top + rc.bottom) / 2;
        let th = rc.bottom - rc.top;
        modal_shell::aa::rounded(dc, rc, modal_shell::px(bar, 5), c.low, c.line);
        let span_px = axis.width;
        let px_at = |ms| axis.px(ms);
        let [a, b] = range(dialog, s).unwrap_or([0, s.preview.duration]);
        let (xa, xb) = (px_at(a), px_at(b).max(px_at(a) + 2));
        SetDCBrushColor(
            dc,
            modal_shell::bgr(modal_shell::aa::mix(c.low, c.accent, 1, 10)),
        );
        let sel_rc = RECT {
            left: xa,
            top: rc.top + 2,
            right: xb,
            bottom: rc.bottom - 2,
        };
        FillRect(dc, &sel_rc, brush);
        if let Some(wave) = s.preview.waveform.as_ref().filter(|wave| !wave.is_empty()) {
            let inner_h = (th - modal_shell::px(bar, 12)).max(4);
            let bar_w = ((span_px as usize) / wave.len() / 2).max(1) as i32;
            for (i, &amp) in wave.iter().enumerate() {
                let x = rc.left + pad + ((i as i64 * span_px) / wave.len() as i64) as i32;
                let bh = ((i32::from(amp) * inner_h) / 255).max(2);
                let in_sel = x >= xa && x <= xb;
                SetDCBrushColor(
                    dc,
                    modal_shell::bgr(if in_sel { c.accent } else { c.scroll }),
                );
                let bar_rc = RECT {
                    left: x,
                    top: cy - bh / 2,
                    right: (x + bar_w).min(rc.right - pad),
                    bottom: cy + (bh + 1) / 2,
                };
                FillRect(dc, &bar_rc, brush);
            }
        }
        let font = SendMessageW(dialog, WM_GETFONT, None, None);
        let plan = *s.plan.borrow();
        let selected_idx = s.selected_seg.get();
        for (i, seg) in plan.segments().iter().enumerate() {
            let (mut start, mut end) = (seg.start_ms, seg.end_ms);
            if let Some(segments_ui::TimelineDrag::SegEdge {
                index,
                is_end,
                preview_ms,
                ..
            }) = s.drag_end.get()
            {
                if index == i {
                    if is_end {
                        end = preview_ms
                            .clamp(start + otter_core::record_timeline_edits::MIN_SEG_MS, b);
                    } else {
                        start = preview_ms
                            .clamp(a, end - otter_core::record_timeline_edits::MIN_SEG_MS);
                    }
                }
            }
            let xs = px_at(start).max(xa);
            let xe = px_at(end).min(xb);
            if xe > xs + 1 {
                let seg_rc = RECT {
                    left: xs,
                    top: rc.top + modal_shell::px(bar, 5),
                    right: xe,
                    bottom: rc.bottom - modal_shell::px(bar, 5),
                };
                draw_segment_block(bar, dc, seg_rc, seg.op, selected_idx == Some(i), font);
            }
        }
        if let Some(segments_ui::TimelineDrag::NewSeg(_, anchor_ms, current_ms, true)) =
            s.drag_end.get()
        {
            let xs = px_at(anchor_ms.min(current_ms)).max(xa);
            let xe = px_at(anchor_ms.max(current_ms)).min(xb);
            if xe > xs + 1 {
                let draft = RECT {
                    left: xs,
                    top: rc.top + 2,
                    right: xe,
                    bottom: rc.bottom - 2,
                };
                draw_segment_block(bar, dc, draft, SegmentOp::Speed4x, true, font);
            }
        }
        let hw = modal_shell::px(bar, 3).max(2);
        let hh = (th / 2 - 2).max(3);
        for hx in [xa, xb] {
            SetDCBrushColor(dc, modal_shell::bgr(c.accent));
            let handle = RECT {
                left: hx - hw / 2,
                top: cy - hh,
                right: hx - hw / 2 + hw,
                bottom: cy + hh,
            };
            FillRect(dc, &handle, brush);
        }
        axis.paint(bar, dc, s, [a, b], true);
        Ok(())
    });
}

pub(in crate::desktop::record_entry::export_dialog) unsafe fn set_scrub_ms(
    dialog: HWND,
    s: &State,
    ms: u32,
    dragging_end: bool,
) {
    let Some([a, b]) = range(dialog, s) else {
        return;
    };
    let (id, previous, next, focus) = if dragging_end {
        (34, b, ms.clamp(a + 1, s.preview.duration), ScrubFocus::End)
    } else {
        (32, a, ms.min(b - 1), ScrubFocus::Start)
    };
    s.focus.set(focus);
    if next != previous && s.trim_fields.set(dialog, id, next).is_ok() {
        update(dialog, s);
    } else {
        invalidate_player_views(dialog);
    }
}
