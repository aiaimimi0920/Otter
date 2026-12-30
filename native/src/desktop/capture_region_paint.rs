//! Complete frozen-image and selection-decoration drawing offscreen before submission; reuse main's signal-yellow outer stroke and size label.
use super::{Mode, Selection};
use crate::desktop::{buffered_paint, image::Image};
use windows::{
    core::{w, Error, Result},
    Win32::{Foundation::*, Graphics::Gdi::*, UI::HiDpi::GetDpiForWindow},
};

const SIGNAL: COLORREF = COLORREF(0x38ffd9); // main: #d9ff38
const PANEL: COLORREF = COLORREF(0x18120e); // main: #0e1218

#[derive(Clone, Copy)]
pub(super) struct Placement {
    stroke: RECT,
    badge: RECT,
}

// Keep a spanning selection intact; anchor its size badge to the physical display
// with the largest intersection, never to a gap in the virtual desktop.
pub(super) fn placement(
    client: RECT,
    origin: POINT,
    displays: &[[i32; 4]],
    rect: Option<RECT>,
) -> Placement {
    let mut placement = Placement {
        stroke: client,
        badge: client,
    };
    let Some(rect) = rect else { return placement };
    let mut largest = 0;
    for &[l, t, r, b] in displays {
        let display = RECT {
            left: l - origin.x,
            top: t - origin.y,
            right: r - origin.x,
            bottom: b - origin.y,
        };
        let w = rect.right.min(display.right) - rect.left.max(display.left);
        let h = rect.bottom.min(display.bottom) - rect.top.max(display.top);
        let area = i64::from(w.max(0)) * i64::from(h.max(0));
        if area > largest {
            largest = area;
            placement.badge = display;
            if w == rect.right - rect.left && h == rect.bottom - rect.top {
                placement.stroke = display;
                break;
            }
        }
    }
    placement
}

pub(super) fn decoration_bounds(rect: RECT, dpi: u32) -> RECT {
    let scale = |value: i32| (value * dpi as i32 + 48) / 96;
    let pad = scale(6);
    RECT {
        left: rect.left.saturating_sub(scale(640)),
        top: rect.top.saturating_sub(scale(32)),
        right: rect
            .right
            .saturating_add(pad)
            .max(rect.left.saturating_add(scale(640))),
        bottom: rect.bottom.saturating_add(scale(32)),
    }
}

pub(super) unsafe fn invalidate_selection_change(
    hwnd: HWND,
    before: Option<RECT>,
    after: Option<RECT>,
    dpi: u32,
) {
    match (
        before.map(|r| decoration_bounds(r, dpi)),
        after.map(|r| decoration_bounds(r, dpi)),
    ) {
        (Some(a), Some(b)) => {
            let _ = InvalidateRect(Some(hwnd), Some(&a), false);
            let _ = InvalidateRect(Some(hwnd), Some(&b), false);
        }
        (Some(r), None) | (None, Some(r)) => {
            let _ = InvalidateRect(Some(hwnd), Some(&r), false);
        }
        (None, None) => {}
    }
}

pub(super) unsafe fn paint(hwnd: HWND, state: &Selection<'_>, dc: HDC, dirty: &RECT) -> Result<()> {
    if dirty.right <= dirty.left || dirty.bottom <= dirty.top {
        return Ok(());
    }
    // Performance audit optimization (Tier 2.5):
    // Reserve pixel budget only for the `dirty` update rectangle rather than the entire 4K/dual-4K frozen desktop
    // (`31.6–66.4 MiB`), matching `buffered_paint::Frame::begin(dc, dirty)`'s actual offscreen surface size.
    let dirty_bytes = crate::viewport::checked_image_bytes(
        (dirty.right - dirty.left) as u32,
        (dirty.bottom - dirty.top) as u32,
    )
    .ok_or_else(|| Error::new(E_INVALIDARG, "Capture dirty region exceeds image budget"))?;
    let _lease = crate::pixels::reserve(dirty_bytes)
        .ok_or_else(|| Error::new(E_OUTOFMEMORY, "Capture paint buffer budget exhausted"))?;
    let Some(frame) = buffered_paint::Frame::begin(dc, dirty)? else {
        return Ok(());
    };
    render_clipped(
        frame.dc,
        state.image,
        Some(*dirty),
        state.preview_rect(),
        GetDpiForWindow(hwnd).clamp(96, 768),
        state.mode != Mode::Quick,
        placement(
            RECT {
                right: state.image.width as i32,
                bottom: state.image.height as i32,
                ..Default::default()
            },
            state.origin,
            state.hud.get().map_or(&[], |h| h.displays()),
            state.preview_rect(),
        ),
    )?;
    frame.commit()
}

#[cfg_attr(not(test), allow(dead_code))]
unsafe fn render(
    dc: HDC,
    image: &Image,
    selection: Option<RECT>,
    dpi: u32,
    handles: bool,
) -> Result<()> {
    let client = RECT {
        right: image.width as i32,
        bottom: image.height as i32,
        ..Default::default()
    };
    render_clipped(
        dc,
        image,
        None,
        selection,
        dpi,
        handles,
        placement(client, POINT::default(), &[], selection),
    )
}

unsafe fn render_clipped(
    dc: HDC,
    image: &Image,
    dirty: Option<RECT>,
    selection: Option<RECT>,
    dpi: u32,
    handles: bool,
    placement: Placement,
) -> Result<()> {
    let height = image.height as i32;
    let width = image.width as i32;
    let (top, bottom) = match dirty {
        Some(rect) => (rect.top.clamp(0, height), rect.bottom.clamp(0, height)),
        None => (0, height),
    };
    if top < bottom && width > 0 {
        let rows = (bottom - top) as u32;
        let stride = image.width as usize * 4;
        let slice = &image.pixels[top as usize * stride..bottom as usize * stride];
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -(rows as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // Performance audit optimization (Tier 2.5):
        // Upload only the `[top..bottom]` scanline band intersecting `dirty` instead of pushing all 2,160+ rows of the
        // frozen desktop on every pointer move.
        if SetDIBitsToDevice(
            dc,
            0,
            top,
            image.width,
            rows,
            0,
            0,
            0,
            rows,
            slice.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        ) == 0
        {
            return Err(Error::new(E_FAIL, "Cannot draw frozen capture"));
        }
    }
    decorations_with_suffix(dc, selection, dpi, handles, false, placement, (None, None))
}
pub(super) unsafe fn decorations_with_suffix(
    dc: HDC,
    selection: Option<RECT>,
    dpi: u32,
    handles: bool,
    opaque_label: bool,
    placement: Placement,
    labels: (Option<&'static str>, Option<&str>),
) -> Result<()> {
    if let Some(rect) = selection {
        let scale = |value: i32| (value * dpi as i32 + 48) / 96;
        let width = scale(2);
        // Prefer the outer stroke; only move it inward where an edge would be invisible.
        let screen = placement.stroke;
        let mut outline = edges(rect, width);
        outline[0].top = outline[0].top.max(screen.top);
        outline[0].bottom = outline[0].top + width;
        outline[1].bottom = outline[1].bottom.min(screen.bottom);
        outline[1].top = outline[1].bottom - width;
        outline[2].left = outline[2].left.max(screen.left);
        outline[2].right = outline[2].left + width;
        outline[3].right = outline[3].right.min(screen.right);
        outline[3].left = outline[3].right - width;
        for mut edge in outline {
            edge.left = edge.left.max(screen.left);
            edge.right = edge.right.min(screen.right);
            fill(dc, &edge, SIGNAL)?;
        }
        if handles {
            let half = scale(3);
            for point in crate::desktop::capture_selection::handles(rect) {
                let handle = RECT {
                    left: point.x - half,
                    top: point.y - half,
                    right: point.x + half + 1,
                    bottom: point.y + half + 1,
                };
                if FrameRect(dc, &handle, HBRUSH(GetStockObject(WHITE_BRUSH).0)) == 0 {
                    return Err(Error::from_win32());
                }
            }
        }
        badge::label(
            dc,
            rect,
            dpi,
            opaque_label,
            placement.badge,
            labels.0,
            labels.1,
        )?;
    }
    Ok(())
}

fn edges(rect: RECT, width: i32) -> [RECT; 4] {
    [
        RECT {
            left: rect.left - width,
            top: rect.top - width,
            right: rect.right + width,
            bottom: rect.top,
        },
        RECT {
            left: rect.left - width,
            top: rect.bottom,
            right: rect.right + width,
            bottom: rect.bottom + width,
        },
        RECT {
            left: rect.left - width,
            right: rect.left,
            ..rect
        },
        RECT {
            left: rect.right,
            right: rect.right + width,
            ..rect
        },
    ]
}
unsafe fn fill(dc: HDC, rect: &RECT, color: COLORREF) -> Result<()> {
    SetDCBrushColor(dc, color);
    if FillRect(dc, rect, HBRUSH(GetStockObject(DC_BRUSH).0)) == 0 {
        return Err(Error::from_win32());
    }
    Ok(())
}
#[path = "capture_region_label.rs"]
mod badge;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
use badge::label_text;
pub(super) use badge::{clear_cached_resources, instruction};

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_region_paint_tests.rs"]
mod tests;
