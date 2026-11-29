//! A write-only semantic layer: the caller supplies a clear destination, not a
//! screenshot. Recording sources have no such clearance and never call this code.
use super::*;
use hints::Action;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

const SIDE: i32 = 16;
// Spans are relative to a fixed 16×16 stamp. No font, payload, bitmap history,
// cursor, input string or source pixel can affect the stamp.
pub(super) fn spans(
    action: Option<Action>,
    tile: RECT,
    exclusions: Option<&[RECT]>,
    mut write: impl FnMut(i32, i32, i32),
) {
    let (Some(a), Some(blocked)) = (action, exclusions) else {
        return;
    };
    if tile.right.checked_sub(tile.left) != Some(SIDE)
        || tile.bottom.checked_sub(tile.top) != Some(SIDE)
        || blocked.len() > 64
        || blocked.iter().any(|r| {
            r.left >= r.right
                || r.top >= r.bottom
                || (r.left < tile.right
                    && tile.left < r.right
                    && r.top < tile.bottom
                    && tile.top < r.bottom)
        })
    {
        return;
    }
    for y in 0..SIDE {
        // Solid record disc or right-facing play triangle. Emit opaque ink only.
        let dy = (2 * y - 15).abs();
        let mut start = None;
        for x in 0..=SIDE {
            let dx = 2 * x - 15;
            let ink = x < SIDE
                && match a {
                    Action::Start => dx * dx + dy * dy <= 121,
                    Action::Resume => x >= 4 && 2 * (x - 4) + dy <= 17,
                };
            match (start, ink) {
                (None, true) => start = Some(x),
                (Some(first), false) => {
                    write(tile.left + first, tile.left + x, tile.top + y);
                    start = None;
                }
                _ => {}
            }
        }
    }
}
pub(in super::super) unsafe fn refresh(h: HWND) {
    if let Ok(icon) = GetDlgItem(Some(h), 17) {
        let _ = InvalidateRect(Some(icon), None, false);
        let _ = UpdateWindow(icon);
    }
}
pub(super) unsafe fn install(h: HWND, s: &Hud) -> Result<()> {
    SetWindowSubclass(
        GetDlgItem(Some(h), 17)?,
        Some(proc),
        1,
        s as *const _ as usize,
    )
    .ok()
}
unsafe extern "system" fn proc(
    icon: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(icon, Some(proc), id);
    }
    if msg != WM_PAINT {
        return DefSubclassProc(icon, msg, w, l);
    }
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(icon, &mut ps);
    let mut area = RECT::default();
    if !dc.is_invalid() && GetClientRect(icon, &mut area).is_ok() {
        // Erase the previous stamp even when this paint cannot prove eligibility.
        FillRect(dc, &area, GetSysColorBrush(COLOR_3DFACE));
        let s = &*(data as *const Hud);
        if let Ok(h) = GetParent(icon) {
            let a = s.hint.symbol(h, &s.flags.proof, Instant::now());
            let side = area.right.min(area.bottom);
            let edge = |n| (i64::from(n) * i64::from(side) / i64::from(SIDE)) as i32;
            // This isolated, excluded child owns its whole background; this is
            // not an assertion about a recording frame or any outside window.
            spans(
                a,
                RECT {
                    left: 0,
                    top: 0,
                    right: SIDE,
                    bottom: SIDE,
                },
                Some(&[]),
                |lo, hi, y| {
                    let row = RECT {
                        left: edge(lo),
                        right: edge(hi),
                        top: edge(y),
                        bottom: edge(y + 1),
                    };
                    FillRect(dc, &row, GetSysColorBrush(COLOR_BTNTEXT));
                },
            );
        }
    }
    let _ = EndPaint(icon, &ps);
    LRESULT(0)
}
