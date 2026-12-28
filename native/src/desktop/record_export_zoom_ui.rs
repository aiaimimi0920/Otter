//! Export modal dual-track Auto-Zoom timeline (`20 DIP` capsule track + pure vector controls),
//! scale chips (`1.5× / 1.8× / 2.2× / 2.5×`), drag-resize handles, and preview focus retargeting.
use super::*;
use crate::desktop::modal_shell::{self, aa, controls::Style};
use otter_core::{
    record_auto_zoom::{ZoomPlan, ZoomSegment, MAX_ZOOM_SEGMENTS},
    wave3_prefs::ZoomScalePreset,
};
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture, VK_DELETE},
    Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
};

#[path = "record_export_zoom_icons.rs"]
mod zoom_icons;
pub(super) use zoom_icons::draw_icon_button;

pub(super) const ID_ZOOM_TRACK: u16 = 60;
pub(super) const ID_ZOOM_AUTO: u16 = 61;
pub(super) const ID_ZOOM_RIGHT: u16 = 62;
pub(super) const ID_ZOOM_CLEAR: u16 = 63;
pub(super) const ID_ZOOM_S15: u16 = 64;
pub(super) const ID_ZOOM_S18: u16 = 65;
pub(super) const ID_ZOOM_S22: u16 = 66;
pub(super) const ID_ZOOM_S25: u16 = 67;
pub(super) const ID_ZOOM_DELETE: u16 = 68;
pub(super) const ZOOM_TRACK_SUB: usize = 0x5245_5A4D;
pub(super) const PREVIEW_SUB: usize = 0x5245_5056;

pub(super) const ZOOM_SCALES: [(u16, ZoomScalePreset); 4] = [
    (ID_ZOOM_S15, ZoomScalePreset::X15),
    (ID_ZOOM_S18, ZoomScalePreset::X18),
    (ID_ZOOM_S22, ZoomScalePreset::X22),
    (ID_ZOOM_S25, ZoomScalePreset::X25),
];

#[path = "record_export_zoom_drag.rs"]
mod drag;
pub(super) use drag::ZoomDrag;

pub(super) fn zoom_buttons() -> [i32; 8] {
    [
        ID_ZOOM_AUTO,
        ID_ZOOM_RIGHT,
        ID_ZOOM_CLEAR,
        ID_ZOOM_DELETE,
        ID_ZOOM_S15,
        ID_ZOOM_S18,
        ID_ZOOM_S22,
        ID_ZOOM_S25,
    ]
    .map(i32::from)
}

fn available(plan: &ZoomPlan, seg: &ZoomSegment) -> bool {
    plan.len() < MAX_ZOOM_SEGMENTS
        && !plan
            .segments()
            .iter()
            .any(|other| other.start_ms < seg.end_ms && seg.start_ms < other.end_ms)
}

pub(super) fn handle_command(s: &State, id: u16) -> bool {
    match id {
        ID_ZOOM_AUTO | ID_ZOOM_RIGHT => {
            let mut plan = s.zoom.borrow_mut();
            let mut first = None;
            for mut seg in s.suggestions[usize::from(id == ID_ZOOM_RIGHT)]
                .segments()
                .iter()
                .copied()
            {
                if available(&plan, &seg) {
                    seg.scale = s.default_zoom_scale.get().as_f32();
                    first = first.or(plan.insert(seg));
                }
            }
            if let Some(index) = first {
                s.selected_zoom.set(Some(index));
                let seg = plan.segments()[index];
                s.focus.set(ScrubFocus::Playhead(u32::midpoint(
                    seg.start_ms,
                    seg.end_ms,
                )));
            }
            true
        }
        ID_ZOOM_DELETE => {
            if let Some(idx) = s.selected_zoom.take() {
                s.zoom.borrow_mut().remove(idx);
            }
            true
        }
        ID_ZOOM_CLEAR => {
            *s.zoom.borrow_mut() = ZoomPlan::empty();
            s.selected_zoom.set(None);
            true
        }
        _ => {
            if let Some(&(_, preset)) = ZOOM_SCALES.iter().find(|&&(bid, _)| bid == id) {
                s.default_zoom_scale.set(preset);
                if let Some(idx) = s.selected_zoom.get() {
                    s.zoom.borrow_mut().set_scale(idx, preset.as_f32());
                }
                return true;
            }
            false
        }
    }
}

pub(super) unsafe fn update_controls(h: HWND, s: &State) {
    let len = s.zoom.borrow().len();
    let sel = s.selected_zoom.get().filter(|&i| i < len);
    s.selected_zoom.set(sel);
    for (id, suggestions) in [ID_ZOOM_AUTO, ID_ZOOM_RIGHT]
        .into_iter()
        .zip(&s.suggestions)
    {
        if let Ok(btn) = GetDlgItem(Some(h), i32::from(id)) {
            let enabled = suggestions
                .segments()
                .iter()
                .any(|seg| available(&s.zoom.borrow(), seg));
            let _ = EnableWindow(btn, enabled);
        }
    }
    if let Ok(clr) = GetDlgItem(Some(h), i32::from(ID_ZOOM_CLEAR)) {
        let _ = EnableWindow(clr, len > 0);
    }
    if let Ok(del) = GetDlgItem(Some(h), i32::from(ID_ZOOM_DELETE)) {
        let _ = EnableWindow(del, sel.is_some());
    }
    for (id, _) in ZOOM_SCALES {
        if let Ok(btn) = GetDlgItem(Some(h), i32::from(id)) {
            let _ = EnableWindow(btn, sel.is_some());
            let _ = InvalidateRect(Some(btn), None, false);
        }
    }
    if let Ok(bar) = GetDlgItem(Some(h), i32::from(ID_ZOOM_TRACK)) {
        let _ = InvalidateRect(Some(bar), None, false);
    }
}

pub(super) fn style_for_button(s: &State, id: u16) -> Option<(Style, u32)> {
    match id {
        ID_ZOOM_AUTO | ID_ZOOM_RIGHT => Some((Style::Pill { active: false }, modal_shell::BG_CARD)),
        ID_ZOOM_CLEAR => Some((Style::Ghost, modal_shell::BG_CARD)),
        _ => {
            let &(_, preset) = ZOOM_SCALES.iter().find(|&&(bid, _)| bid == id)?;
            let active = s
                .selected_zoom
                .get()
                .and_then(|i| {
                    s.zoom
                        .borrow()
                        .segments()
                        .get(i)
                        .map(|seg| ZoomScalePreset::from_f32(seg.scale) == preset)
                })
                .unwrap_or(false);
            Some((Style::Segment { active }, modal_shell::BG_CARD))
        }
    }
}

pub(super) unsafe fn install_subclasses(h: HWND, s: &State) -> Result<()> {
    zoom_icons::bind_tooltips(h);
    let raw = (s as *const State) as usize;
    let bar = GetDlgItem(Some(h), i32::from(ID_ZOOM_TRACK))?;
    SetWindowSubclass(bar, Some(zoom_track_proc), ZOOM_TRACK_SUB, raw).ok()?;
    let pv = GetDlgItem(Some(h), 30)?;
    SetWindowSubclass(pv, Some(preview_input::preview_proc), PREVIEW_SUB, raw).ok()
}

unsafe fn bar_px(bar: HWND, ms: u32, duration: u32) -> i32 {
    let mut rc = RECT::default();
    let _ = GetClientRect(bar, &mut rc);
    let pad = modal_shell::px(bar, 6);
    let span = (rc.right - rc.left - pad * 2).max(1) as i64;
    rc.left + pad + ((i64::from(ms) * span) / i64::from(duration.max(1))) as i32
}

unsafe fn px_to_ms(bar: HWND, x: i32, duration: u32) -> u32 {
    segments_ui::px_to_ms(bar, x, duration)
}

unsafe fn paint_zoom_track(bar: HWND, out_dc: HDC, dialog: HWND, s: &State) {
    let mut rc = RECT::default();
    let _ = GetClientRect(bar, &mut rc);
    let _ = neuro_mini_ui::paint_batch::control(out_dc, rc, |dc| {
        let t = crate::desktop::strip_theme::current();
        let c = t.colors();
        let ink = neuro_mini_ui::theme::Feedback::Info.ink(t);
        aa::fill(dc, rc, c.panel);
        aa::rounded(dc, rc, modal_shell::px(bar, 4), c.low, c.line);
        let dur = s.preview.duration.max(1);
        let font = SendMessageW(dialog, WM_GETFONT, None, None);
        if font.0 != 0 {
            SelectObject(dc, HGDIOBJ(font.0 as _));
        }
        SetBkMode(dc, TRANSPARENT);
        let (plan, sel) = s.zoom_drag.get().map_or_else(
            || (*s.zoom.borrow(), s.selected_zoom.get()),
            |drag| drag.preview(bar, s),
        );
        for (i, seg) in plan.segments().iter().enumerate() {
            let x0 = bar_px(bar, seg.start_ms, dur);
            let x1 = bar_px(bar, seg.end_ms, dur).max(x0 + 6);
            let cap_rc = RECT {
                left: x0,
                top: rc.top + modal_shell::px(bar, 5),
                right: x1,
                bottom: rc.bottom - modal_shell::px(bar, 5),
            };
            let is_sel = sel == Some(i);
            let fill = aa::mix(c.panel, ink, if is_sel { 14 } else { 7 }, 100);
            let border = if is_sel { c.text } else { ink };
            layout::draw_clip(dc, bar, cap_rc, fill, border, is_sel);
            if cap_rc.right - cap_rc.left >= modal_shell::px(bar, 24) {
                SetTextColor(dc, modal_shell::bgr(ink));
                let mut wide: Vec<u16> = ZoomScalePreset::from_f32(seg.scale)
                    .label()
                    .encode_utf16()
                    .collect();
                let mut trc = cap_rc;
                DrawTextW(
                    dc,
                    &mut wide,
                    &mut trc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
        }
        if let ScrubFocus::Playhead(t) = s.focus.get() {
            let xp = bar_px(bar, t, dur);
            aa::fill(
                dc,
                RECT {
                    left: xp,
                    top: rc.top + 1,
                    right: xp + 1,
                    bottom: rc.bottom - 1,
                },
                c.text,
            );
        }
        Ok(())
    });
}

unsafe extern "system" fn zoom_track_proc(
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
                paint_zoom_track(bar, dc, dialog, s);
            }
            let _ = EndPaint(bar, &ps);
            LRESULT(0)
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            paint_zoom_track(bar, HDC(wp.0 as _), dialog, s);
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if GetCapture().is_invalid() => {
            player::stop_play(dialog, s);
            if let Some(span) = range(dialog, s) {
                let drag = ZoomDrag::begin(bar, s, lp.0 as i16 as i32, span);
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(bar));
                SetCapture(bar);
                if GetCapture() == bar {
                    s.zoom_drag.set(Some(drag));
                }
                let _ = InvalidateRect(Some(bar), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if GetCapture() == bar => {
            if let Some(mut drag) = s.zoom_drag.get() {
                drag.x = lp.0 as i16 as i32;
                s.zoom_drag.set(Some(drag));
                let _ = InvalidateRect(Some(bar), None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if GetCapture() == bar => {
            if let Some(mut drag) = s.zoom_drag.take() {
                drag.x = lp.0 as i16 as i32;
                drag.finish(bar, s);
            }
            let _ = ReleaseCapture();
            update(dialog, s);
            LRESULT(0)
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if s.zoom_drag.take().is_some() {
                let _ = InvalidateRect(Some(bar), None, false);
                if msg == WM_CANCELMODE && GetCapture() == bar {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 == VK_DELETE.0 as usize => {
            if s.zoom_drag.get().is_none() {
                handle_command(s, ID_ZOOM_DELETE);
            }
            update(dialog, s);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            s.zoom_drag.set(None);
            let _ = RemoveWindowSubclass(bar, Some(zoom_track_proc), id);
            DefSubclassProc(bar, msg, wp, lp)
        }
        _ => DefSubclassProc(bar, msg, wp, lp),
    }
}
