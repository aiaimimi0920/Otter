//! The parent paints each shared track; native buttons keep keyboard/focus behavior.
use super::*;
use windows::core::w;

const GROUP: windows::core::PCWSTR = w!("Otter.Modal.Segment");
const TRACKS: windows::core::PCWSTR = w!("Otter.Modal.SegmentGroups");
pub(in crate::desktop) const TRACK: u32 = 0x141820;

pub(in crate::desktop) unsafe fn clear(parent: HWND) {
    let _ = RemovePropW(parent, TRACKS);
}

pub(in crate::desktop) unsafe fn register(parent: HWND, groups: &[&[i32]]) -> Result<()> {
    if groups.is_empty() {
        return Ok(());
    }
    SetPropW(parent, TRACKS, Some(HANDLE(groups.len() as _)))?;
    for (group, ids) in groups.iter().enumerate() {
        for id in *ids {
            SetPropW(
                GetDlgItem(Some(parent), *id)?,
                GROUP,
                Some(HANDLE((group + 1) as _)),
            )?;
        }
    }
    Ok(())
}

pub(super) unsafe fn paint(parent: HWND, dc: HDC) {
    let count = GetPropW(parent, TRACKS).0 as usize;
    if count == 0 {
        return;
    }
    let mut bounds = vec![None; count];
    let mut child = GetWindow(parent, GW_CHILD).unwrap_or_default();
    while !child.is_invalid() {
        let group = GetPropW(child, GROUP).0 as usize;
        // A hidden parent is valid for WM_PRINT, but inactive tabs are not.
        if group != 0 && GetWindowLongPtrW(child, GWL_STYLE) & WS_VISIBLE.0 as isize != 0 {
            if let Some(r) = super::child_rect(parent, child) {
                let slot: &mut Option<RECT> = &mut bounds[group - 1];
                *slot = Some(match *slot {
                    Some(b) => RECT {
                        left: b.left.min(r.left),
                        top: b.top.min(r.top),
                        right: b.right.max(r.right),
                        bottom: b.bottom.max(r.bottom),
                    },
                    None => r,
                });
            }
        }
        child = GetWindow(child, GW_HWNDNEXT).unwrap_or_default();
    }
    for rc in bounds.into_iter().flatten() {
        track(parent, dc, aa::inset(rc, -px(parent, 2)));
    }
}

pub(in crate::desktop) unsafe fn track(hwnd: HWND, dc: HDC, rc: RECT) {
    let (track, edge) =
        theme(hwnd).map_or((TRACK, BORDER_CARD), |t| (t.colors().low, t.colors().edge));
    aa::rounded(dc, rc, px(hwnd, 6), track, edge);
}
