//! Live selection draws only color-key backgrounds, outer strokes, and dimensions; never copy the desktop for previews.
use super::*;
pub(super) const KEY: COLORREF = COLORREF(0xff00ff);

pub(super) unsafe fn paint(hwnd: HWND, state: &Selection) -> Result<()> {
    let mut paint = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut paint);
    let result = render(hwnd, state, dc, &paint.rcPaint);
    let _ = EndPaint(hwnd, &paint);
    result
}
pub(super) unsafe fn render(hwnd: HWND, state: &Selection, dc: HDC, dirty: &RECT) -> Result<()> {
    if dirty.right <= dirty.left || dirty.bottom <= dirty.top {
        return Ok(());
    }
    if hwnd != state.outline.get() {
        if FillRect(dc, dirty, HBRUSH(GetStockObject(BLACK_BRUSH).0)) == 0 {
            return Err(Error::from_win32());
        }
        return Ok(());
    }
    let bytes = crate::viewport::checked_image_bytes(
        (dirty.right - dirty.left) as u32,
        (dirty.bottom - dirty.top) as u32,
    )
    .ok_or_else(|| Error::new(E_INVALIDARG, "Selection paint exceeds image budget"))?;
    let _lease = crate::pixels::reserve(bytes)
        .ok_or_else(|| Error::new(E_OUTOFMEMORY, "Selection paint budget exhausted"))?;
    let Some(frame) = super::super::super::buffered_paint::Frame::begin(dc, dirty)? else {
        return Ok(());
    };
    SetDCBrushColor(frame.dc, KEY);
    if FillRect(frame.dc, dirty, HBRUSH(GetStockObject(DC_BRUSH).0)) == 0 {
        return Err(Error::from_win32());
    }
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds)?;
    let preset = (state.purpose == Purpose::Ordinary)
        .then(|| match state.intent.get() {
            Intent::SilentOcr => Some(crate::ui_text::text("capture-badge-silent-ocr")),
            Intent::QuickSave => Some(crate::ui_text::text("capture-badge-quick-save")),
            Intent::Pin => Some(crate::ui_text::text("capture-size-quick")),
            Intent::QuickAccess => Some(crate::ui_text::text("capture-size-quick-on")),
            _ => None,
        })
        .flatten();
    let cycle_tag = (state.purpose == Purpose::Ordinary)
        .then(|| state.cycle.borrow().badge_text())
        .flatten();
    let suffix = match (preset, cycle_tag.as_deref()) {
        (Some(p), Some(c)) => Some(format!("{p} · {c}")),
        _ => None,
    };
    if state.purpose == Purpose::Ordinary && state.boolean.borrow().active {
        super::boolean_paint::render(hwnd, state, frame.dc, bounds, preset)?;
    } else {
        super::super::drawing::decorations_with_suffix(
            frame.dc,
            state.preview(),
            windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).clamp(96, 768),
            state.adjusting.get(),
            true,
            (state.purpose == Purpose::Ordinary && !state.adjusting.get()).then_some((
                bounds,
                if state.intent.get() == Intent::QuickAccess {
                    "capture-release-quick-hint"
                } else {
                    "capture-release-hint"
                },
            )),
            suffix.as_deref().or(preset).or(cycle_tag.as_deref()),
        )?;
    }
    delay::paint(state, frame.dc);
    frame.commit()
}
