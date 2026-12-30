//! The interactive HWND owns only the header and the active canvas target.
use super::*;
pub(super) unsafe fn install(
    hwnd: HWND,
    input: &Input,
    key: LayoutKey,
    resized: bool,
    relayout: bool,
) -> Result<()> {
    let (width, _, dpi, viewport, trimming, _) = key;
    let panoramic = input.recording.has_panoramic();
    let strip = input.recording.nav.zoom.strip();
    let edge = px(20, dpi);
    let header = px(if panoramic { 96 } else { 48 }, dpi);
    let bottom = input.recording.trim.stage.get().bottom;
    let button = |x, y, w, h| RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    let buttons = [
        (108, button(edge, header, width - 2 * edge, edge)),
        (109, button(0, header + edge, edge, bottom - header - edge)),
        (
            110,
            button(width - edge, header + edge, edge, bottom - header - edge),
        ),
        (111, button(edge, bottom, width - 2 * edge, edge)),
    ];
    let r = viewport.unwrap_or_default();
    let combined = OwnedRegion(CreateRectRgn(r.left, r.top, r.right, r.bottom));
    if combined.0.is_invalid() {
        return Err(Error::from_win32());
    }
    if panoramic {
        let top = OwnedRegion(CreateRectRgn(0, 0, width, header));
        if top.0.is_invalid()
            || CombineRgn(Some(combined.0), Some(combined.0), Some(top.0), RGN_OR) == RGN_ERROR
        {
            return Err(Error::from_win32());
        }
        if relayout {
            sidecar_ui::layout_buttons(hwnd, strip, dpi, trimming)?;
        }
    }
    for (id, r) in buttons.into_iter().filter(|_| !panoramic) {
        let part = OwnedRegion(CreateRectRgn(r.left, r.top, r.right, r.bottom));
        if part.0.is_invalid()
            || CombineRgn(Some(combined.0), Some(combined.0), Some(part.0), RGN_OR) == RGN_ERROR
        {
            return Err(Error::from_win32());
        }
        if !resized {
            continue;
        }
        let control = GetDlgItem(Some(hwnd), id)?;
        SetWindowPos(
            control,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOREDRAW,
        )?;
    }
    if SetWindowRgn(hwnd, Some(combined.0), false) == 0 {
        return Err(Error::from_win32());
    }
    std::mem::forget(combined); // The window owns the region on success; RAII still releases error paths.
    input.recording.overlay_layout.set(Some(key));
    input.recording.nav.viewport.set(viewport);
    Ok(())
}
