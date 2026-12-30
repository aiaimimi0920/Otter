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
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).clamp(96, 768);
        super::super::drawing::decorations_with_suffix(
            frame.dc,
            state.preview(),
            dpi,
            state.adjusting.get(),
            true,
            super::super::drawing::placement(
                bounds,
                state.origin,
                state.hud.get().map_or(&[], |h| h.displays()),
                state.preview(),
            ),
            (
                (state.purpose == Purpose::Ordinary && !state.adjusting.get()).then_some(
                    if state.intent.get() == Intent::QuickAccess {
                        "capture-release-quick-hint"
                    } else {
                        "capture-release-hint"
                    },
                ),
                suffix.as_deref().or(preset).or(cycle_tag.as_deref()),
            ),
        )?;
        // The borderless selector has no visible caption, even over an empty desktop.
        if state.purpose.window_or_region() && !state.model.get().is_dragging() {
            let draw = |area| {
                super::super::drawing::instruction(
                    frame.dc,
                    area,
                    dirty,
                    dpi,
                    state.purpose.title(),
                )
            };
            if let Some(hud) = state.hud.get() {
                for &[l, t, r, b] in hud.displays() {
                    let display = RECT {
                        left: l - state.origin.x,
                        top: t - state.origin.y,
                        right: r - state.origin.x,
                        bottom: b - state.origin.y,
                    };
                    if IntersectRect(&mut RECT::default(), &display, dirty).as_bool() {
                        draw(display)?;
                    }
                }
            } else {
                draw(bounds)?;
            }
        }
    }
    delay::paint(state, frame.dc);
    frame.commit()
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn tutorial_and_recording_show_mode_before_hover_and_hide_it_on_drag() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let area = RECT {
            left: 0,
            top: 0,
            right: 960,
            bottom: 320,
        };
        for purpose in [
            Purpose::Tutorial,
            Purpose::Recording,
            Purpose::Ordinary,
            Purpose::Delayed,
        ] {
            let result = select_with_targets(area, vec![], vec![], None, false, purpose, |hwnd| {
                let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection);
                let bitmap = crate::software_dib::Bitmap::new(
                    windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                        width: 960,
                        height: 320,
                    },
                )
                .unwrap();
                let visible = || {
                    render(state.outline.get(), state, bitmap.dc(), &area).unwrap();
                    GdiFlush().ok().unwrap();
                    // Only glyphs, not the magenta clear color or the dark panel, have bright green.
                    bitmap.pixels().iter().any(|p| p[1] > 128)
                };
                assert_eq!(
                    visible(),
                    matches!(purpose, Purpose::Tutorial | Purpose::Recording),
                    "{}",
                    purpose.title()
                );
                SendMessageW(
                    hwnd,
                    WM_LBUTTONDOWN,
                    Some(WPARAM(1)),
                    Some(LPARAM(60 | (110 << 16))),
                );
                assert!(!visible(), "{}", purpose.title());
                if purpose == Purpose::Recording {
                    // The hidden fixture cannot own the foreground. Interrupted recording
                    // must retire its input layer rather than consume the next drag.
                    SendMessageW(
                        hwnd,
                        WM_MOUSEMOVE,
                        Some(WPARAM(1)),
                        Some(LPARAM(110 | (140 << 16))),
                    );
                    SendMessageW(hwnd, WM_CANCELMODE, None, None);
                    assert!(state.done.get() && !state.accepted.get());
                }
                SendMessageW(hwnd, WM_CLOSE, None, None);
            })
            .unwrap();
            assert!(result.is_none());
        }
    });
}
