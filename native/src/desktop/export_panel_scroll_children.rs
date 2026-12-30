//! Clip both native paint/hit testing and the WM_PRINT path used by atomic modal transitions.
use super::*;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

const HOOK: usize = 0x4F54_5650;

fn fixed(id: i32) -> bool {
    use layout::*;
    matches!(
        id,
        PREVIEW_ID
            | FILE_EDIT_ID
            | DIR_EDIT_ID
            | BROWSE_ID
            | ORIGINAL_DRAFT
            | PREVIEW_HEADING
            | PREVIEW_BEFORE
            | PREVIEW_AFTER
            | PREVIEW_EXTENT
            | OVERWRITE_ID
            | STATUS_LABEL_ID
    ) || [
        IDOK.0,
        IDCANCEL.0,
        modal_shell::TITLE_ID.into(),
        modal_shell::CLOSE_ID.into(),
    ]
    .contains(&id)
}

unsafe fn controls(hwnd: HWND) -> impl Iterator<Item = HWND> {
    std::iter::successors(GetWindow(hwnd, GW_CHILD).ok(), |&h| {
        GetWindow(h, GW_HWNDNEXT).ok()
    })
    .filter(|&h| !fixed(GetDlgCtrlID(h)))
}

pub(in super::super) unsafe fn install(hwnd: HWND) -> Result<()> {
    use super::super::{beautify, zoom};
    // Dynamically created sliders and density controls must tab in visual order.
    for (id, after) in [
        (layout::QUALITY_ID, layout::QUALITY_LABEL_ID),
        (zoom::ORIGINAL, layout::QUALITY_ID),
        (zoom::CURRENT, zoom::ORIGINAL),
        (zoom::GRID, zoom::CURRENT),
        (beautify::PADDING, beautify::SHADOW_LABEL),
        (beautify::RADIUS, beautify::PADDING),
        (beautify::SHADOW_SLIDER, beautify::RADIUS),
    ] {
        if let Ok(h) = GetDlgItem(Some(hwnd), id) {
            SetWindowPos(
                h,
                Some(GetDlgItem(Some(hwnd), after)?),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW,
            )?;
        }
    }
    for h in controls(hwnd) {
        SetWindowSubclass(h, Some(child), HOOK, hwnd.0 as usize).ok()?;
    }
    Ok(())
}

pub(super) struct Row {
    pub(super) hwnd: HWND,
    pub(super) bounds: RECT,
    clip: Option<(i32, i32)>,
}

pub(super) unsafe fn capture(hwnd: HWND) -> Result<Vec<Row>> {
    controls(hwnd)
        .filter(|&h| GetWindowLongW(h, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0)
        .map(|h| {
            let mut bounds = RECT::default();
            GetWindowRect(h, &mut bounds)?;
            let _ = MapWindowPoints(
                None,
                Some(hwnd),
                std::slice::from_raw_parts_mut((&mut bounds as *mut RECT).cast::<POINT>(), 2),
            );
            Ok(Row {
                hwnd: h,
                bounds,
                clip: None,
            })
        })
        .collect()
}

/// Apply regions before opening an HDWP, so a failed region cannot leak a batch.
/// SWP_NOREDRAW leaves the old frame intact until the viewport publishes all rows.
pub(super) unsafe fn place(rows: &mut [Row], body: RECT, dy: i32) -> Result<()> {
    let mut moves = Vec::new();
    for row in rows {
        if let Some(y) = row.position(body, dy)? {
            moves.push((row.hwnd, row.bounds.left, y));
        }
    }
    if moves.is_empty() {
        return Ok(());
    }
    let mut batch = BeginDeferWindowPos(moves.len() as i32)?;
    for (h, x, y) in moves {
        batch = DeferWindowPos(
            batch,
            h,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_NOCOPYBITS,
        )?;
    }
    EndDeferWindowPos(batch)
}

impl Row {
    unsafe fn position(&mut self, body: RECT, dy: i32) -> Result<Option<i32>> {
        let rc = self.bounds;
        let top = rc.top - dy;
        let h = (rc.bottom - rc.top).max(0);
        let first = (body.top - top).clamp(0, h);
        let last = (body.bottom - top).clamp(0, h);
        // An empty HRGN alone can still leave child pixels over the fixed file fields
        // on a layered redraw. Park the HWND above the client, keeping WS_VISIBLE
        // for Tab and the logical bounds for reveal. Partial rows stay in place.
        let (top, clip) = if first == last {
            if self.clip == Some((0, 0)) {
                return Ok(None);
            }
            (-h, (0, 0))
        } else {
            (top, (first, last))
        };
        let already_placed = self.clip.is_none() && top == rc.top;
        // capture() follows the unscrolled layout. Most controls have neither a
        // custom region nor a translation; leave those HWNDs alone on first show.
        if self.clip.is_none()
            && clip == (0, h)
            && GetWindowRgnBox(self.hwnd, &mut RECT::default()) == RGN_ERROR
        {
            self.clip = Some(clip);
        }
        if self.clip != Some(clip) {
            let region = if clip == (0, h) {
                None
            } else {
                let r = CreateRectRgn(0, clip.0, rc.right - rc.left, clip.1);
                if r.is_invalid() {
                    return Err(E_OUTOFMEMORY.into());
                }
                Some(r)
            };
            if SetWindowRgn(self.hwnd, region, false) == 0 {
                if let Some(r) = region {
                    let _ = DeleteObject(r.into());
                }
                return Err(E_FAIL.into());
            }
            self.clip = Some(clip);
        }
        Ok((!already_placed).then_some(top))
    }
}

unsafe extern "system" fn child(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let parent = HWND(data as _);
    let combo = GetDlgCtrlID(h) == layout::SPLIT_COMBO_ID;
    match msg {
        WM_PRINT | WM_PRINTCLIENT if wp.0 != 0 => {
            let mut rc = RECT::default();
            match GetWindowRgnBox(h, &mut rc) {
                NULLREGION => return LRESULT(0),
                RGN_ERROR => (),
                _ => {
                    let dc = HDC(wp.0 as _);
                    let saved = SaveDC(dc);
                    if saved == 0 {
                        return LRESULT(0);
                    }
                    IntersectClipRect(dc, rc.left, rc.top, rc.right, rc.bottom);
                    let result = DefSubclassProc(h, msg, wp, lp);
                    let _ = RestoreDC(dc, saved);
                    return result;
                }
            }
        }
        WM_MOUSEWHEEL if !combo || SendMessageW(h, CB_GETDROPPEDSTATE, None, None).0 == 0 => {
            SendMessageW(parent, msg, Some(wp), Some(lp));
            return LRESULT(0);
        }
        WM_KEYDOWN if !combo && matches!(wp.0 as u16, 0x21 | 0x22) => {
            SendMessageW(parent, input::PAGE, Some(wp), None);
            return LRESULT(0);
        }
        WM_SETFOCUS | WM_KEYDOWN => {
            SendMessageW(parent, input::REVEAL, Some(WPARAM(h.0 as usize)), None);
        }
        CB_SETCURSEL if combo => {
            let result = DefSubclassProc(h, msg, wp, lp);
            SendMessageW(parent, input::SPLIT_CHANGED, None, None);
            return result;
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(child), id);
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}
