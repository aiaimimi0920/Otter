//! Playback-only scrubber. The wide input strip surrounds a two-DIP line;
//! neither pointer movement nor release sends commands to the edit tracks.
use super::*;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
    Shell::{DefSubclassProc, RemoveWindowSubclass},
};

pub(super) unsafe fn install(dialog: HWND, s: &State) -> Result<()> {
    let bar = GetDlgItem(Some(dialog), i32::from(layout::ID_SEEK))?;
    SetWindowSubclass(
        bar,
        Some(proc),
        usize::from(layout::ID_SEEK),
        s as *const _ as usize,
    )
    .ok()
}

unsafe fn paint(bar: HWND, dc: HDC, dialog: HWND, s: &State) {
    let mut rc = RECT::default();
    if GetClientRect(bar, &mut rc).is_err() {
        return;
    }
    let px = |n| modal_shell::px(bar, n);
    let cy = i32::midpoint(rc.top, rc.bottom);
    let radius = px(4);
    let left = rc.left + radius;
    let right = rc.right - radius;
    let track = RECT {
        left,
        right,
        top: cy - px(1),
        bottom: cy + px(1),
    };
    let span = range(dialog, s);
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |dc| {
        use modal_shell::aa;
        let c = crate::desktop::strip_theme::current().colors();
        aa::fill(dc, rc, c.panel);
        aa::fill(dc, track, c.scroll);
        let Some([a, b]) = span else { return Ok(()) };
        let elapsed = preview_ms(s.focus.get(), [a, b]) - a;
        let width = i64::from((right - left).max(1));
        let x = left + (i64::from(elapsed) * width / i64::from((b - a - 1).max(1))) as i32;
        aa::fill(dc, RECT { right: x, ..track }, c.accent);
        let thumb = RECT {
            left: x - radius,
            right: x + radius,
            top: cy - radius,
            bottom: cy + radius,
        };
        aa::rounded(dc, thumb, radius, c.accent, c.accent);
        Ok(())
    });
}

unsafe fn seek(bar: HWND, dialog: HWND, s: &State, x: i32) {
    let Some([a, b]) = range(dialog, s) else {
        return;
    };
    let mut rc = RECT::default();
    if GetClientRect(bar, &mut rc).is_err() {
        return;
    }
    let radius = modal_shell::px(bar, 4);
    let width = i64::from((rc.right - rc.left - 2 * radius).max(1));
    let dx = i64::from(x - rc.left - radius).clamp(0, width);
    let t = a + ((dx * i64::from(b - a - 1) + width / 2) / width) as u32;
    if s.focus.replace(ScrubFocus::Playhead(t)) != ScrubFocus::Playhead(t) {
        player::invalidate_player_views(dialog);
    }
}

unsafe extern "system" fn proc(
    bar: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    raw: usize,
) -> LRESULT {
    let s = &*(raw as *const State);
    if msg == WM_NCDESTROY {
        s.seeking.set(false);
        let _ = RemoveWindowSubclass(bar, Some(proc), id);
        return DefSubclassProc(bar, msg, wp, lp);
    }
    let Ok(dialog) = GetParent(bar) else {
        return DefSubclassProc(bar, msg, wp, lp);
    };
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(bar, &mut ps);
            if !dc.is_invalid() {
                paint(bar, dc, dialog, s);
            }
            let _ = EndPaint(bar, &ps);
        }
        WM_PRINTCLIENT if wp.0 != 0 => paint(bar, HDC(wp.0 as _), dialog, s),
        WM_SETCURSOR => {
            if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                SetCursor(Some(cursor));
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK
            if GetCapture().is_invalid() && range(dialog, s).is_some() =>
        {
            SetCapture(bar);
            if GetCapture() == bar {
                // Freeze timer advancement, not playback state. Release resumes only if playing.
                s.seeking.set(true);
                seek(bar, dialog, s, lp.0 as i16 as i32);
            }
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if s.seeking.get() && GetCapture() == bar => {
            seek(bar, dialog, s, lp.0 as i16 as i32);
            if msg == WM_LBUTTONUP {
                s.seeking.set(false);
                let _ = ReleaseCapture();
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            s.seeking.set(false);
            if msg == WM_CANCELMODE && GetCapture() == bar {
                let _ = ReleaseCapture();
            }
        }
        _ => return DefSubclassProc(bar, msg, wp, lp),
    }
    LRESULT(0)
}
