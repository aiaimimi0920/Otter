//! Export modal interactive player & dual-handle waveform timeline:
//! - Fixes frozen start-frame bug on right-handle scrub (`ScrubFocus::End => end_ms - 1`).
//! - 50ms loop playback across `[start, end)` and 64-bar audio waveform visualization.
#[path = "record_export_timeline.rs"]
mod export_timeline;
pub(super) use export_timeline::{paint_timeline, preview_tag, set_scrub_ms};

use super::*;
use otter_core::record_timecode::format_timecode;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
    Shell::DefSubclassProc,
};

pub(super) const PLAY_TIMER_ID: usize = 0x5245_504C;
pub(super) const PLAY_TICK_MS: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop::record_entry) enum ScrubFocus {
    Start,
    End,
    Playhead(u32),
}

pub(in crate::desktop::record_entry) fn preview_ms(
    focus: ScrubFocus,
    [start, end]: [u32; 2],
) -> u32 {
    match focus {
        ScrubFocus::Start => start,
        ScrubFocus::End => end.saturating_sub(1).max(start),
        ScrubFocus::Playhead(t) => t.clamp(start, end.saturating_sub(1).max(start)),
    }
}

pub(in crate::desktop::record_entry) unsafe fn stop_play(h: HWND, s: &State) {
    if s.playing.replace(false) {
        let _ = KillTimer(Some(h), PLAY_TIMER_ID);
        let _ = SetDlgItemTextW(
            h,
            layout::ID_PLAY as i32,
            &HSTRING::from(ui_text::text("record-preview-play")),
        );
    }
}

pub(super) unsafe fn toggle_play(h: HWND, s: &State) {
    if s.playing.get() {
        stop_play(h, s);
        return;
    }
    let Some([a, b]) = range(h, s) else { return };
    let cur = match s.focus.get() {
        ScrubFocus::Playhead(t) if t >= a && t < b => t,
        _ => a,
    };
    if SetTimer(Some(h), PLAY_TIMER_ID, PLAY_TICK_MS, None) == 0 {
        return;
    }
    s.focus.set(ScrubFocus::Playhead(cur));
    s.playing.set(true);
    let _ = SetDlgItemTextW(
        h,
        layout::ID_PLAY as i32,
        &HSTRING::from(ui_text::text("record-preview-pause")),
    );
    invalidate_player_views(h);
}

pub(in crate::desktop::record_entry) unsafe fn on_play_tick(h: HWND, s: &State) {
    if !s.playing.get() || s.seeking.get() {
        return;
    }
    let Some([a, b]) = range(h, s) else {
        stop_play(h, s);
        return;
    };
    let mut plan = *s.plan.borrow();
    plan.set_trim(a, b);
    if !plan.is_valid_export() {
        stop_play(h, s);
        return;
    }
    let cur = match s.focus.get() {
        ScrubFocus::Playhead(t) => t,
        _ => a,
    };
    let next = plan.advance_preview_cursor(cur, PLAY_TICK_MS);
    s.focus.set(ScrubFocus::Playhead(next));
    invalidate_player_views(h);
}

pub(super) unsafe fn invalidate_player_views(h: HWND) {
    for id in [
        30,
        i32::from(layout::ID_SEEK),
        i32::from(TIMELINE_ID),
        i32::from(zoom_ui::ID_ZOOM_TRACK),
    ] {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            let _ = InvalidateRect(Some(ctl), None, false);
        }
    }
}

pub(super) unsafe extern "system" fn timeline_proc(
    bar: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    raw: usize,
) -> LRESULT {
    let s = &*(raw as *const State);
    let Ok(dialog) = GetParent(bar) else {
        return DefSubclassProc(bar, msg, wp, lp);
    };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(bar, &mut ps);
            if !dc.is_invalid() {
                paint_timeline(bar, dc, dialog, s);
            }
            let _ = EndPaint(bar, &ps);
            LRESULT(0)
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            paint_timeline(bar, HDC(wp.0 as _), dialog, s);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !GetCapture().is_invalid() {
                return LRESULT(0);
            }
            stop_play(dialog, s);
            let x = lp.0 as i16 as i32;
            let drag = segments_ui::begin_timeline_drag(bar, dialog, s, x);
            s.drag_end.set(Some(drag));
            SetCapture(bar);
            if GetCapture() == bar && s.drag_end.get().is_some() {
                match drag {
                    segments_ui::TimelineDrag::Trim(end) => set_scrub_ms(bar, dialog, s, x, end),
                    segments_ui::TimelineDrag::NewSeg(..) => {
                        let _ = InvalidateRect(Some(bar), None, false);
                    }
                    _ => update(dialog, s),
                }
            } else {
                s.drag_end.set(None);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if GetCapture() == bar => {
            if let Some(drag) = s.drag_end.get() {
                let next =
                    segments_ui::update_timeline_drag(bar, dialog, s, lp.0 as i16 as i32, drag);
                s.drag_end.set(Some(next));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if GetCapture() == bar => {
            if let Some(drag) = s.drag_end.take() {
                segments_ui::finish_timeline_drag(bar, dialog, s, lp.0 as i16 as i32, drag);
                if GetCapture() == bar {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_CANCELMODE => {
            if s.drag_end.take().is_some() {
                let _ = InvalidateRect(Some(bar), None, false);
                if GetCapture() == bar {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if s.drag_end.take().is_some() {
                let _ = InvalidateRect(Some(bar), None, false);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = windows::Win32::UI::Shell::RemoveWindowSubclass(bar, Some(timeline_proc), id);
            DefSubclassProc(bar, msg, wp, lp)
        }
        _ => DefSubclassProc(bar, msg, wp, lp),
    }
}
