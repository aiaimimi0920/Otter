//! A single source-time axis and playhead shared by both studio tracks.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};

pub(super) struct Axis {
    pub bounds: RECT,
    pub left: i32,
    pub width: i64,
    duration: i64,
}

impl Axis {
    pub(super) unsafe fn new(bar: HWND, duration: u32) -> Self {
        let mut bounds = RECT::default();
        let _ = GetClientRect(bar, &mut bounds);
        let pad = modal_shell::px(bar, 6);
        Self {
            bounds,
            left: bounds.left + pad,
            width: i64::from((bounds.right - bounds.left - 2 * pad).max(1)),
            duration: i64::from(duration.max(1)),
        }
    }

    pub(super) fn px(&self, ms: u32) -> i32 {
        self.left + (i64::from(ms) * self.width / self.duration) as i32
    }

    pub(super) fn ms(&self, x: i32) -> u32 {
        let dx = i64::from(x - self.left).clamp(0, self.width);
        ((dx * self.duration + self.width / 2) / self.width) as u32
    }

    pub(super) unsafe fn rail(&self, bar: HWND) -> RECT {
        let inset = modal_shell::px(bar, 2);
        RECT {
            top: self.bounds.top + inset,
            bottom: self.bounds.bottom - inset,
            ..self.bounds
        }
    }

    pub(super) unsafe fn paint(&self, bar: HWND, dc: HDC, s: &State, span: [u32; 2], upper: bool) {
        let color = crate::desktop::strip_theme::current().colors().accent;
        let x = self.px(preview_ms(s.focus.get(), span));
        let width = modal_shell::px(bar, 2).max(2);
        let left = x - width / 2;
        modal_shell::aa::fill(
            dc,
            RECT {
                left,
                right: left + width,
                ..self.bounds
            },
            color,
        );
        let radius = modal_shell::px(bar, 5);
        let top = if upper {
            self.bounds.top
        } else {
            self.bounds.bottom - radius
        };
        modal_shell::aa::fill(
            dc,
            RECT {
                left: x - radius,
                right: x + radius,
                top,
                bottom: top + radius,
            },
            color,
        );
    }
}

pub(super) unsafe fn move_to(bar: HWND, dialog: HWND, s: &State, x: i32) {
    let Some([a, b]) = range(dialog, s) else {
        return;
    };
    let t = Axis::new(bar, s.preview.duration).ms(x).clamp(a, b - 1);
    if s.focus.replace(ScrubFocus::Playhead(t)) != ScrubFocus::Playhead(t) {
        player::invalidate_player_views(dialog);
    }
}

/// The head and the narrow margins above/below clips scrub without editing.
/// The center of each lane still supports drawing a new clip and moving edges.
pub(super) unsafe fn message(bar: HWND, dialog: HWND, s: &State, msg: u32, lp: LPARAM) -> bool {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if !GetCapture().is_invalid() {
                return true;
            }
            let Some(span) = range(dialog, s) else {
                return true;
            };
            let axis = Axis::new(bar, s.preview.duration);
            let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
            let margin = modal_shell::px(bar, 6);
            let head = axis.px(preview_ms(s.focus.get(), span));
            // Trim handles and clips under the line keep their center hit targets.
            // Clip bodies handle their own click-to-select and drag-to-seek.
            if y >= margin && y < axis.bounds.bottom - margin {
                if x.abs_diff(head) > modal_shell::px(bar, 4) as u32 {
                    return false;
                }
                let hits = |a, b| (axis.px(a) - margin..=axis.px(b) + margin).contains(&x);
                let edit_target = if GetDlgCtrlID(bar) == i32::from(TIMELINE_ID) {
                    span.into_iter().any(|ms| hits(ms, ms))
                        || s.plan
                            .borrow()
                            .segments()
                            .iter()
                            .any(|seg| hits(seg.start_ms, seg.end_ms))
                } else {
                    s.zoom
                        .borrow()
                        .segments()
                        .iter()
                        .any(|seg| hits(seg.start_ms, seg.end_ms))
                };
                if edit_target {
                    return false;
                }
            }
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(bar));
            SetCapture(bar);
            if GetCapture() == bar {
                // Freeze timer advancement, not playback state. Release resumes only if playing.
                s.seeking.set(Some(bar));
                move_to(bar, dialog, s, x);
            }
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if s.seeking.get() == Some(bar) && GetCapture() == bar => {
            move_to(bar, dialog, s, lp.0 as i16 as i32);
            if msg == WM_LBUTTONUP {
                s.seeking.set(None);
                let _ = ReleaseCapture();
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED | WM_NCDESTROY if s.seeking.get() == Some(bar) => {
            s.seeking.set(None);
            if msg == WM_CANCELMODE && GetCapture() == bar {
                let _ = ReleaseCapture();
            }
            return false;
        }
        _ => return false,
    }
    true
}
