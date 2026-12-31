//! Host geometry for the ratio compound control and the two joined strip edges.
use crate::win_prelude::foundation::*;
use windows::core::Result;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, InvalidateRect, MapWindowPoints, HDC, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetClassNameW, GetDlgItem, GetWindow, GetWindowRect, SendMessageW,
    SetWindowPos, GW_OWNER, SWP_NOACTIVATE, SWP_NOREDRAW, SWP_NOZORDER, WM_NCDESTROY, WM_PAINT,
    WM_PRINTCLIENT, WM_WINDOWPOSCHANGED,
};

const JOIN: usize = 0x4f54_4a4e;
#[path = "edit_property_ruler_tip.rs"]
pub(in crate::desktop) mod ruler_tip;

pub(in crate::desktop) unsafe fn sync(panel: HWND, root: HWND, active: bool) -> Result<()> {
    // Empty fields hide the cached property HWND without destroying it. Never
    // patch the primary's standalone rounded corners using stale geometry.
    for (window, other) in [(panel, root), (root, panel)] {
        let mut peer = 0;
        let attached = GetWindowSubclass(window, Some(paint), JOIN, Some(&mut peer)).as_bool();
        if active && (!attached || peer != other.0 as usize) {
            SetWindowSubclass(window, Some(paint), JOIN, other.0 as usize).ok()?;
        } else if !active && attached {
            RemoveWindowSubclass(window, Some(paint), JOIN).ok()?;
        } else {
            continue;
        }
        let _ = InvalidateRect(Some(window), None, false);
    }
    if active {
        if let Err(e) = ruler_tip::sync(root) {
            eprintln!("edit-property-ruler-tip: {e}");
        }
        space_ratio(root)?;
    }
    Ok(())
}

// Keep the native lock, edits, step buttons and colon. Reserve two DIP after
// the lock and mirror the two columns around the library's fixed colon slot.
// Add rounded widths rather than rounding adjacent origins independently: at
// 150%, 15 + 13 DIP would otherwise overlap the first EDIT by a pixel.
unsafe fn space_ratio(root: HWND) -> Result<()> {
    let id = i32::from(super::RATIO);
    let Ok(lock) = GetDlgItem(Some(root), id * 4) else {
        return Ok(());
    };
    let dpi = GetDpiForWindow(root).max(96) as i32;
    let px = |dip: i32| (dip * dpi + 48) / 96;
    let mut origin = POINT::default();
    MapWindowPoints(Some(lock), Some(root), std::slice::from_mut(&mut origin));
    let arrows = px(13);
    let first = origin.x + px(15) + px(2);
    let second = origin.x + px(60);
    let number = origin.x + px(54) - first - arrows;
    let mut hold = None;
    for (part, x, w) in [
        (0, first + arrows, number),
        (1, second, number),
        (2, first, arrows),
        (3, first, arrows),
        (4, second + number, arrows),
        (5, second + number, arrows),
    ] {
        let child = GetDlgItem(Some(root), 0x8000 + id * 8 + part)?;
        let mut r = RECT::default();
        GetWindowRect(child, &mut r)?;
        let mut p = POINT {
            x: r.left,
            y: r.top,
        };
        MapWindowPoints(None, Some(root), std::slice::from_mut(&mut p));
        if x == p.x && w == r.right - r.left {
            continue;
        }
        hold.get_or_insert_with(|| neuro_mini_ui::paint_batch::Hold::new(root));
        SetWindowPos(
            child,
            None,
            x,
            p.y,
            w,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Join {
    y: i32,
    inner_y: i32,
    left: i32,
    right: i32,
    width: i32,
    stroke: i32,
}
impl Join {
    fn between(r: RECT, peer: RECT, dpi: u32) -> Option<Self> {
        let width = r.right - r.left;
        let height = r.bottom - r.top;
        let stroke = dpi.max(96).div_ceil(96) as i32;
        let left = r.left.max(peer.left) - r.left;
        let right = r.right.min(peer.right) - r.left;
        if right - left < 2 * stroke || height < 2 * stroke {
            return None;
        }
        let (y, inner_y) = if r.bottom == peer.top {
            (height - stroke, height - 2 * stroke)
        } else if r.top == peer.bottom {
            (0, stroke)
        } else {
            return None;
        };
        Some(Self {
            y,
            inner_y,
            left,
            right,
            width,
            stroke,
        })
    }

    // Extend the actual antialiased stroke, not a hard-coded theme color. A
    // vertical butt cap stops half a DIP short; an overhang needs a matching
    // horizontal return. Keep the rest of the shared edge open.
    unsafe fn finish(self, dc: HDC) -> Result<()> {
        let n = self.stroke;
        for (x, offset) in [(self.left, -n), (self.right - n, n)] {
            let (src_x, src_y) = if x == 0 || x == self.width - n {
                (x, self.inner_y)
            } else if (0..=self.width - n).contains(&(x + offset)) {
                (x + offset, self.y)
            } else {
                continue;
            };
            BitBlt(dc, x, self.y, n, n, Some(dc), src_x, src_y, SRCCOPY)?;
        }
        Ok(())
    }
}

unsafe fn join(window: HWND, peer: HWND) -> Option<Join> {
    let mut r = RECT::default();
    let mut other = RECT::default();
    GetWindowRect(window, &mut r).ok()?;
    GetWindowRect(peer, &mut other).ok()?;
    Join::between(r, other, GetDpiForWindow(window))
}

unsafe extern "system" fn paint(
    window: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    peer: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(window, Some(paint), id);
    }
    if matches!(msg, WM_PAINT | WM_PRINTCLIENT) {
        if let Some(seam) = join(window, HWND(peer as _)) {
            // Keep the library's single buffered child pass, including EDIT
            // selection and caret. WM_PRINTCLIENT draws just its own shell.
            let draw = |out: HDC| {
                DefSubclassProc(window, WM_PRINTCLIENT, WPARAM(out.0 as usize), lp);
                if let Err(e) = seam.finish(out) {
                    eprintln!("edit-property-caps: {e}");
                }
                Ok(())
            };
            let result = if msg == WM_PAINT {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut ps);
                let result = neuro_mini_ui::paint_batch::window(window, dc, draw);
                let _ = EndPaint(window, &ps);
                result
            } else {
                draw(HDC(wp.0 as _))
            };
            if let Err(e) = result {
                eprintln!("edit-property-join: {e}");
            }
            return LRESULT(0);
        }
    }
    DefSubclassProc(window, msg, wp, lp)
}
