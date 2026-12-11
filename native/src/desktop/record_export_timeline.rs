//! Timeline waveform painting, speed/cut segment blocks, preview labels,
//! and pointer-to-trim mapping.
use super::*;
use crate::desktop::record_entry::export_dialog::export_panel::value;
use otter_core::record_timeline_edits::SegmentOp;

pub(in crate::desktop::record_entry::export_dialog) fn preview_tag(
    focus: ScrubFocus,
    span: [u32; 2],
) -> String {
    let ms = preview_ms(focus, span);
    let key = match focus {
        ScrubFocus::Start => "record-preview-start-tag",
        ScrubFocus::End => "record-preview-end-tag",
        ScrubFocus::Playhead(_) => "record-preview-play-tag",
    };
    ui_text::format(key, &[("time", format_timecode(ms).into())])
}

unsafe fn draw_segment_block(
    bar: HWND,
    dc: HDC,
    rc: RECT,
    op: SegmentOp,
    selected: bool,
    font: LRESULT,
) {
    let (fill, border, text_rgb) = if op == SegmentOp::Cut {
        (
            0x2D1A1E,
            if selected { 0xF7F8EF } else { 0xF87171 },
            0xFCA5A5,
        )
    } else {
        (
            0x252E20,
            if selected { 0xF7F8EF } else { 0xD9FF38 },
            0xD9FF38,
        )
    };
    modal_shell::aa::rounded(dc, rc, modal_shell::px(bar, 3), fill, border);
    if selected {
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        SetDCBrushColor(dc, modal_shell::bgr(0xF7F8EF));
        let ew = modal_shell::px(bar, 2).max(2);
        for ex in [rc.left, (rc.right - ew).max(rc.left)] {
            let ear = RECT {
                left: ex,
                top: rc.top + 1,
                right: (ex + ew).min(rc.right),
                bottom: rc.bottom - 1,
            };
            FillRect(dc, &ear, brush);
        }
    }
    if rc.right - rc.left >= modal_shell::px(bar, 14) {
        if font.0 != 0 {
            SelectObject(dc, HGDIOBJ(font.0 as _));
        }
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, modal_shell::bgr(text_rgb));
        let mut wide: Vec<u16> = op.badge().encode_utf16().collect();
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
    let mut rc = RECT::default();
    let _ = GetClientRect(bar, &mut rc);
    let _ = neuro_mini_ui::paint_batch::control(out_dc, rc, |dc| {
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        SetDCBrushColor(dc, modal_shell::bgr(modal_shell::BG_CARD));
        FillRect(dc, &rc, brush);
        let pad = modal_shell::px(bar, 6);
        let cy = (rc.top + rc.bottom) / 2;
        let th = rc.bottom - rc.top;
        modal_shell::aa::rounded(dc, rc, modal_shell::px(bar, 5), 0x090C11, 0x292C31);
        let dur = s.preview.duration.max(1) as i64;
        let span_px = (rc.right - rc.left - pad * 2).max(1) as i64;
        let px_at = |ms: u32| rc.left + pad + ((i64::from(ms) * span_px) / dur) as i32;
        let [a, b] = range(dialog, s).unwrap_or([0, s.preview.duration]);
        let (xa, xb) = (px_at(a), px_at(b).max(px_at(a) + 2));
        SetDCBrushColor(dc, modal_shell::bgr(0x28311F));
        let sel_rc = RECT {
            left: xa,
            top: rc.top + 2,
            right: xb,
            bottom: rc.bottom - 2,
        };
        FillRect(dc, &sel_rc, brush);
        if let Some(wave) = &s.preview.waveform {
            let inner_h = (th - 6).max(4);
            let bar_w = ((span_px as usize) / wave.len()).max(1) as i32;
            for (i, &amp) in wave.iter().enumerate() {
                let x = rc.left + pad + ((i as i64 * span_px) / wave.len() as i64) as i32;
                let bh = ((i32::from(amp) * inner_h) / 255).max(2);
                let in_sel = x >= xa && x <= xb;
                SetDCBrushColor(
                    dc,
                    modal_shell::bgr(if in_sel { 0xD9FF38 } else { 0x3A414B }),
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
                    top: rc.top + 2,
                    right: xe,
                    bottom: rc.bottom - 2,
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
            SetDCBrushColor(dc, modal_shell::bgr(modal_shell::accent()));
            let handle = RECT {
                left: hx - hw / 2,
                top: cy - hh,
                right: hx - hw / 2 + hw,
                bottom: cy + hh,
            };
            FillRect(dc, &handle, brush);
        }
        if let ScrubFocus::Playhead(t) = s.focus.get() {
            let xp = px_at(t);
            SetDCBrushColor(dc, modal_shell::bgr(0xF8FAFC));
            let line = RECT {
                left: xp - 1,
                top: rc.top + 2,
                right: xp + 1,
                bottom: rc.bottom - 2,
            };
            FillRect(dc, &line, brush);
        }
        Ok(())
    });
}

pub(in crate::desktop::record_entry::export_dialog) unsafe fn set_scrub_ms(
    bar: HWND,
    dialog: HWND,
    s: &State,
    x: i32,
    dragging_end: bool,
) {
    let mut rc = RECT::default();
    let _ = GetClientRect(bar, &mut rc);
    let pad = modal_shell::px(bar, 6);
    let w = (rc.right - rc.left - pad * 2).max(1);
    let ratio = ((x - pad) as f64 / f64::from(w)).clamp(0.0, 1.0);
    let ms = (ratio * f64::from(s.preview.duration)).round() as u32;
    let cur_a = value(dialog, 32)
        .unwrap_or(0)
        .min(s.preview.duration.saturating_sub(1));
    let cur_b = value(dialog, 34)
        .unwrap_or(s.preview.duration)
        .clamp(1, s.preview.duration);
    s.focus.set(if dragging_end {
        ScrubFocus::End
    } else {
        ScrubFocus::Start
    });
    if dragging_end {
        let next_b = ms.clamp(cur_a.saturating_add(1), s.preview.duration);
        let _ = SetDlgItemTextW(dialog, 34, &HSTRING::from(next_b.to_string()));
    } else {
        let next_a = ms.min(cur_b.saturating_sub(1));
        let _ = SetDlgItemTextW(dialog, 32, &HSTRING::from(next_a.to_string()));
    }
}
