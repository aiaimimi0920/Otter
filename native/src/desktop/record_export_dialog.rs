//! Dark-glass screen-recording export modal with interactive dual-handle trim bar.
//! Post-stop, local-only format consent: an unprotected dialog cannot return a choice.
use super::{
    codec::{Choice, Format},
    *,
};
use crate::desktop::modal_shell::{self, controls::Style};
use std::cell::Cell;
use windows::Win32::{
    System::SystemServices::SS_OWNERDRAW,
    UI::{
        Controls::DRAWITEMSTRUCT,
        Input::KeyboardAndMouse::{EnableWindow, GetCapture, ReleaseCapture, SetCapture},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

const USER: WINDOW_LONG_PTR_INDEX =
    WINDOW_LONG_PTR_INDEX((2 * std::mem::size_of::<isize>()) as i32);
const TIMELINE_ID: u16 = 36;
const TIMELINE_SUB: usize = 0x5245_4354;
#[path = "record_export_layout.rs"]
mod layout;
use layout::{template, CARDS, FOOTER_Y};

const FORMATS: [(u16, Format); 3] = [(20, Format::Webp), (21, Format::Gif), (22, Format::Mp4)];

struct State {
    preview: preview::Preview,
    anchor: Option<RECT>,
    ready: Cell<bool>,
    drag_end: Cell<Option<bool>>,
    selected: Cell<Format>,
    choice: Cell<Option<Choice>>,
    error: Cell<Option<Error>>,
}

impl State {
    fn new(preview: preview::Preview) -> Self {
        Self::with_anchor(preview, None)
    }

    fn with_anchor(preview: preview::Preview, anchor: Option<RECT>) -> Self {
        Self {
            preview,
            anchor,
            ready: Cell::new(false),
            drag_end: Cell::new(None),
            selected: Cell::new(Format::Mp4),
            choice: Cell::new(None),
            error: Cell::new(None),
        }
    }
}

unsafe fn value(h: HWND, id: i32) -> Option<u32> {
    let mut buf = [0u16; 8];
    let n = GetDlgItemTextW(h, id, &mut buf) as usize;
    if !(1..=6).contains(&n) {
        return None;
    }
    buf[..n].iter().try_fold(0u32, |v, &c| {
        (48..=57)
            .contains(&c)
            .then(|| v.checked_mul(10)?.checked_add(u32::from(c - 48)))
            .flatten()
    })
}

unsafe fn range(h: HWND, s: &State) -> Option<[u32; 2]> {
    let (a, b) = (value(h, 32)?, value(h, 34)?);
    (a < b && b <= s.preview.duration).then_some([a, b])
}

unsafe fn update(h: HWND, s: &State) {
    let summary = range(h, s).map_or_else(String::new, |[a, b]| {
        ui_text::format(
            "record-trim-summary",
            &[(
                "seconds",
                format!("{:.2}", f64::from(b - a) / 1000.0).into(),
            )],
        )
    });
    let _ = SetDlgItemTextW(h, 39, &HSTRING::from(summary));
    if let Ok(button) = GetDlgItem(Some(h), 1) {
        let _ = EnableWindow(button, range(h, s).is_some());
    }
    let text = match range(h, s) {
        Some([a, b]) => ui_text::format(
            "record-trim-info",
            &[
                ("selected", (b - a).to_string().into()),
                ("total", s.preview.duration.to_string().into()),
                ("bytes", s.preview.bytes.to_string().into()),
                // Only an estimate for the lossless source, never a prediction
                // of GIF/H.264 size or a substitute for the sink quota.
                (
                    "estimate",
                    (s.preview.bytes * u64::from(b - a))
                        .div_ceil(u64::from(s.preview.duration))
                        .to_string()
                        .into(),
                ),
            ],
        ),
        None => ui_text::text("record-trim-invalid").to_string(),
    };
    let _ = SetDlgItemTextW(h, 35, &HSTRING::from(text));
    for id in [30, i32::from(TIMELINE_ID)] {
        if let Ok(panel) = GetDlgItem(Some(h), id) {
            let _ = InvalidateRect(Some(panel), None, false);
        }
    }
}

unsafe fn protect(h: HWND) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    Ok(())
}

unsafe fn paint_timeline(bar: HWND, out_dc: HDC, dialog: HWND, s: &State) {
    let mut rc = RECT::default();
    let _ = GetClientRect(bar, &mut rc);
    let _ = neuro_mini_ui::paint_batch::control(out_dc, rc, |dc| {
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        SetDCBrushColor(dc, modal_shell::bgr(modal_shell::BG_CARD));
        FillRect(dc, &rc, brush);
        let pad = modal_shell::px(bar, 6);
        let cy = (rc.top + rc.bottom) / 2;
        let th = rc.bottom - rc.top;
        modal_shell::aa::rounded(dc, rc, modal_shell::px(bar, 6), 0x12161D, 0x2B323E);
        let dur = s.preview.duration.max(1) as i64;
        let span_px = (rc.right - rc.left - pad * 2).max(1) as i64;
        let [a, b] = range(dialog, s).unwrap_or([0, s.preview.duration]);
        let xa = rc.left + pad + ((i64::from(a) * span_px) / dur) as i32;
        let xb = rc.left + pad + ((i64::from(b) * span_px) / dur) as i32;
        SetDCBrushColor(dc, modal_shell::bgr(0x3A4523));
        FillRect(
            dc,
            &RECT {
                left: xa,
                top: rc.top + 2,
                right: xb.max(xa + 2),
                bottom: rc.bottom - 2,
            },
            brush,
        );
        let hw = modal_shell::px(bar, 2).max(2);
        let hh = th / 2 - 2;
        SetDCBrushColor(dc, modal_shell::bgr(modal_shell::accent()));
        for hx in [xa, xb] {
            FillRect(
                dc,
                &RECT {
                    left: hx - hw / 2,
                    top: cy - hh,
                    right: hx - hw / 2 + hw,
                    bottom: cy + hh,
                },
                brush,
            );
        }
        Ok(())
    });
}

unsafe extern "system" fn timeline_proc(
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
    let set_ms = |x: i32, dragging_end: bool| {
        let mut rc = RECT::default();
        let _ = GetClientRect(bar, &mut rc);
        let pad = modal_shell::px(bar, 6);
        let w = (rc.right - rc.left - pad * 2).max(1);
        let ratio = ((x - pad) as f64 / f64::from(w)).clamp(0.0, 1.0);
        let ms = (ratio * f64::from(s.preview.duration)).round() as u32;
        let cur_a = value(dialog, 32).unwrap_or(0).min(s.preview.duration - 1);
        let cur_b = value(dialog, 34)
            .unwrap_or(s.preview.duration)
            .clamp(1, s.preview.duration);
        if dragging_end {
            let next_b = ms.clamp(cur_a.saturating_add(1), s.preview.duration);
            let _ = SetDlgItemTextW(dialog, 34, &HSTRING::from(next_b.to_string()));
        } else {
            let next_a = ms.min(cur_b.saturating_sub(1));
            let _ = SetDlgItemTextW(dialog, 32, &HSTRING::from(next_a.to_string()));
        }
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
            let x = lp.0 as i16 as i32;
            let mut rc = RECT::default();
            let _ = GetClientRect(bar, &mut rc);
            let pad = modal_shell::px(bar, 6);
            let w = (rc.right - rc.left - pad * 2).max(1) as i64;
            let dur = s.preview.duration.max(1) as i64;
            let [a, b] = range(dialog, s).unwrap_or([0, s.preview.duration]);
            let xa = rc.left + pad + ((i64::from(a) * w) / dur) as i32;
            let xb = rc.left + pad + ((i64::from(b) * w) / dur) as i32;
            let end_handle = (x - xb).abs() < (x - xa).abs();
            s.drag_end.set(Some(end_handle));
            SetCapture(bar);
            if GetCapture() == bar && s.drag_end.get().is_some() {
                set_ms(x, end_handle);
            } else {
                s.drag_end.set(None);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if GetCapture() == bar => {
            if let Some(end_handle) = s.drag_end.get() {
                set_ms(lp.0 as i16 as i32, end_handle);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP if GetCapture() == bar => {
            if let Some(end_handle) = s.drag_end.take() {
                set_ms(lp.0 as i16 as i32, end_handle);
                if GetCapture() == bar {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_CANCELMODE => {
            if s.drag_end.take().is_some() && GetCapture() == bar {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            s.drag_end.set(None);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(bar, Some(timeline_proc), id);
            DefSubclassProc(bar, msg, wp, lp)
        }
        _ => DefSubclassProc(bar, msg, wp, lp),
    }
}

unsafe fn confirm(h: HWND, s: &State) {
    if let Err(e) = hints::protected(h) {
        s.choice.set(None);
        s.error.set(Some(e));
        let _ = EndDialog(h, 0);
        return;
    }
    let Some(span) = range(h, s) else { return };
    let mut choice = Choice::full(s.selected.get());
    if span != [0, s.preview.duration] {
        choice.range = Some(span);
    }
    s.choice.set(Some(choice));
    let _ = EndDialog(h, 1);
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if let Some(r) = modal_shell::handle_chrome(h, msg, wp, lp, &CARDS, Some(FOOTER_Y)) {
        return r;
    }
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, lp.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const State).as_ref() else {
        return 0;
    };
    match msg {
        WM_INITDIALOG => {
            match protect(h)
                .and_then(|()| modal_shell::install(h, &[32, 34], &[], &[20, 21, 22, 2, 1]))
                .and_then(|()| modal_shell::segments::register(h, &[&[22, 20, 21]]))
                .and_then(|()| modal_shell::field::set_unit(h, 32, modal_shell::field::Unit::Ms))
                .and_then(|()| modal_shell::field::set_unit(h, 34, modal_shell::field::Unit::Ms))
            {
                Ok(()) => {
                    if let Ok(bar) = GetDlgItem(Some(h), i32::from(TIMELINE_ID)) {
                        let _ = SetWindowSubclass(
                            bar,
                            Some(timeline_proc),
                            TIMELINE_SUB,
                            (s as *const State) as usize,
                        );
                    }
                    if s.preview.audio {
                        for id in [20, 21] {
                            if let Ok(button) = GetDlgItem(Some(h), id) {
                                let _ = EnableWindow(button, false);
                            }
                        }
                    }
                    if let Some(anchor) = s.anchor {
                        layout::place_near_anchor(h, anchor);
                    }
                    s.ready.set(true);
                    let total =
                        ui_text::format("record-trim-total", &[("ms", s.preview.duration.into())]);
                    let _ = SetDlgItemTextW(h, 37, &HSTRING::from(total));
                    SendMessageW(h, DM_SETDEFID, Some(WPARAM(1)), None);
                    let _ = SetDlgItemTextW(h, 34, &HSTRING::from(s.preview.duration.to_string()));
                    update(h, s);
                }
                Err(e) => {
                    s.error.set(Some(e));
                    let _ = EndDialog(h, 0);
                }
            }
            1
        }
        WM_COMMAND if s.ready.get() => {
            let id = (wp.0 & 0xffff) as u16;
            let notify = (wp.0 >> 16) as u32;
            if let Some((_, format)) = FORMATS.iter().find(|f| f.0 == id) {
                if notify != BN_CLICKED
                    || !GetDlgItem(Some(h), i32::from(id)).is_ok_and(|b| b.0 as isize == lp.0)
                {
                    return 0;
                }
                if s.preview.audio && *format != Format::Mp4 {
                    return 1;
                }
                s.selected.set(*format);
                modal_shell::present_atomic(h);
                1
            } else if id == 1
                && notify == BN_CLICKED
                && (lp.0 == 0 || GetDlgItem(Some(h), 1).is_ok_and(|b| b.0 as isize == lp.0))
            {
                confirm(h, s);
                1
            } else if matches!(id, 32 | 34) && notify == EN_CHANGE {
                update(h, s);
                1
            } else if id == 2
                && notify == BN_CLICKED
                && (lp.0 == 0 || GetDlgItem(Some(h), 2).is_ok_and(|b| b.0 as isize == lp.0))
            {
                s.choice.set(None);
                let _ = EndDialog(h, 0);
                1
            } else {
                0
            }
        }
        WM_DRAWITEM if lp.0 != 0 && s.ready.get() => {
            let item = &*(lp.0 as *const DRAWITEMSTRUCT);
            if item.CtlID == 30 {
                crate::desktop::dialog_controls::skin::preview(
                    item,
                    range(h, s).map(|span| s.preview.at(span[0])),
                );
                let (w, height) = s.preview.dimensions;
                layout::draw_resolution(item, w, height);
                return 1;
            }
            let (style, bg) = match item.CtlID {
                1 => (Style::Primary, modal_shell::BG_FOOTER),
                20 | 21 | 22 => (
                    Style::Segment {
                        active: FORMATS
                            .iter()
                            .any(|(id, f)| u32::from(*id) == item.CtlID && *f == s.selected.get()),
                    },
                    modal_shell::bg_modal(),
                ),
                2 => (Style::Ghost, modal_shell::BG_FOOTER),
                _ => return 0,
            };
            modal_shell::controls::draw(item, style, bg);
            1
        }
        WM_CLOSE => {
            s.choice.set(None);
            let _ = EndDialog(h, 0);
            1
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(h, USER, 0);
            0
        }
        _ => 0,
    }
}

pub(super) unsafe fn choose(
    owner: HWND,
    preview: preview::Preview,
    anchor: Option<RECT>,
) -> Result<Option<Choice>> {
    let s = State::with_anchor(preview, anchor);
    let code = DialogBoxIndirectParamW(
        None,
        template().as_ptr().cast(),
        Some(owner),
        Some(proc),
        LPARAM(&s as *const _ as isize),
    );
    if code == -1 {
        return Err(Error::from_win32());
    }
    if let Some(e) = s.error.take() {
        return Err(e);
    }
    Ok(s.choice.get().filter(|_| code == 1))
}

#[cfg(test)]
#[path = "record_export_tests.rs"]
mod tests;
