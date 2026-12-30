//! Live 2D coverage minimap renderer and bottom `26 DIP` pure numeric telemetry strip
//! for the `Ctrl+3` panoramic sidecar HUD.
use super::icons::{draw_icon, SidecarIcon};
use super::*;
use crate::desktop::modal_shell::aa;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

use crate::desktop::modal_shell::bgr;
const OUTPUT_BLUE: u32 = 0x2388FF;

// Use the exact same letterbox, envelope origin and rounding for hit testing,
// the live viewport and the crop that compose_panoramic will export.
fn project(
    rc: RECT,
    mm: &crate::long_capture::PanoramicMinimap,
    area: (u32, u32, u32, u32),
) -> RECT {
    let (x, y, w, h) = area;
    let (ew, eh) = mm.envelope_size;
    let scale =
        |p: u32, size: i32, full: u32| (p as f64 * size as f64 / full.max(1) as f64).round() as i32;
    let px = |p| rc.left + scale(p, rc.right - rc.left, ew);
    let py = |p| rc.top + scale(p, rc.bottom - rc.top, eh);
    RECT {
        left: px(x),
        top: py(y),
        right: px(x + w).max(px(x) + 1),
        bottom: py(y + h).max(py(y) + 1),
    }
}

pub(in crate::desktop::capture_input::long_capture_dialog::overlay) fn geometry(
    rc: RECT,
    input: &Input,
) -> Option<(RECT, RECT, RECT)> {
    let guard = input.recording.minimap.borrow();
    let mm = guard.as_ref()?;
    let stage = rc;
    let (ew, eh) = mm.envelope_size;
    let center = |w: i32, h: i32| {
        let left = stage.left + (stage.right - stage.left - w) / 2;
        let top = stage.top + (stage.bottom - stage.top - h) / 2;
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    };
    let image = if let Some(zoom) = input.recording.nav.zoom.projection() {
        let view = zoom.window(mm);
        let visible = center(view.size[0] as i32, view.size[1] as i32);
        let left = visible.left - view.offset[0] as i32;
        let top = visible.top - view.offset[1] as i32;
        RECT {
            left,
            top,
            right: left + view.scaled[0] as i32,
            bottom: top + view.scaled[1] as i32,
        }
    } else if ew as i32 <= stage.right - stage.left && eh as i32 <= stage.bottom - stage.top {
        center(ew as i32, eh as i32)
    } else {
        preview::fitted_rect(stage, [ew, eh])
    };
    let (x, y, w, h) = mm.active_viewport;
    let mut active = project(
        image,
        mm,
        ((x - mm.image.x) as u32, (y - mm.image.y) as u32, w, h),
    );
    // Even a source larger than the available monitor must retain grab edges.
    active.left = active.left.max(stage.left);
    active.top = active.top.max(stage.top);
    active.right = active.right.min(stage.right);
    active.bottom = active.bottom.min(stage.bottom);
    let (x, y, w, h) = mm.effective_output_rect(
        input.recording.panoramic_prefs().crop_mode,
        input.recording.trim.manual.get(),
    );
    Some((
        image,
        active,
        project(
            image,
            mm,
            ((x - mm.image.x) as u32, (y - mm.image.y) as u32, w, h),
        ),
    ))
}

// Thin viewfinders draw three pixels outside the projection. Include their
// whole outline and shift the minimum grab area inward at preview edges.
pub(in crate::desktop::capture_input::long_capture_dialog::overlay) fn hit_rect(
    rc: RECT,
    active: RECT,
    dpi: u32,
) -> RECT {
    let axis = |lo: i32, hi: i32, a: i32, b: i32| {
        let size = (b - a + 2 * px(4, dpi))
            .max(px(22, dpi))
            .min((hi - lo).max(0));
        let start = (a + (b - a - size) / 2).clamp(lo, (hi - size).max(lo));
        (start, start + size)
    };
    let (left, right) = axis(rc.left, rc.right, active.left, active.right);
    let (top, bottom) = axis(rc.top, rc.bottom, active.top, active.bottom);
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

unsafe fn dashed(dc: HDC, rc: RECT, clip: RECT) {
    // A two-pixel dash stays legible over both photos and white documents.
    let start = |edge: i32, lo: i32| edge + (lo - edge).max(0) / 9 * 9;
    for x in (start(rc.left, clip.left)..rc.right.min(clip.right)).step_by(9) {
        for y in [rc.top, rc.bottom - 2] {
            aa::fill(
                dc,
                RECT {
                    left: x,
                    top: y,
                    right: (x + 6).min(rc.right),
                    bottom: y + 2,
                },
                OUTPUT_BLUE,
            );
        }
    }
    for y in (start(rc.top, clip.top)..rc.bottom.min(clip.bottom)).step_by(9) {
        for x in [rc.left, rc.right - 2] {
            aa::fill(
                dc,
                RECT {
                    left: x,
                    top: y,
                    right: x + 2,
                    bottom: (y + 6).min(rc.bottom),
                },
                OUTPUT_BLUE,
            );
        }
    }
}

// Dark keylines keep the grab frame legible on white pages and photos.
// Leave the outer two pixels for the independent blue export dashes.
unsafe fn viewfinder(dc: HDC, active: RECT, dragging: bool) {
    let size = (active.right - active.left).min(active.bottom - active.top);
    let rect = if size >= 14 {
        aa::inset(active, 2)
    } else {
        aa::inset(active, -3)
    };
    let ink = if dragging { 0xFF9945 } else { 0xFF6029 };
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    let old = GetDCBrushColor(dc);
    for (i, color) in [0x171E28, ink, ink, 0x171E28].into_iter().enumerate() {
        let r = aa::inset(rect, i as i32);
        if r.left >= r.right || r.top >= r.bottom {
            break;
        }
        SetDCBrushColor(dc, crate::desktop::modal_shell::bgr(color));
        FrameRect(dc, &r, brush);
    }
    SetDCBrushColor(dc, old);
    if size >= 24 {
        let d = if dragging { 4 } else { 3 };
        for x in [rect.left + 2, rect.right - 2] {
            for y in [rect.top + 2, rect.bottom - 2] {
                let handle = RECT {
                    left: x - d,
                    top: y - d,
                    right: x + d,
                    bottom: y + d,
                };
                aa::fill(dc, handle, 0x171E28);
                aa::fill(
                    dc,
                    aa::inset(handle, 1),
                    if dragging { ink } else { 0xFFFFFF },
                );
            }
        }
    }
}

/// Only the blue dashed line denotes export.
pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn paint_minimap(
    dc: HDC,
    rc: RECT,
    input: &Input,
    theme: Graphite,
    dpi: u32,
) {
    aa::fill(dc, rc, theme.colors().field);
    let Some((dst_rc, active, crop)) = geometry(rc, input) else {
        return;
    };
    let guard = input.recording.minimap.borrow();
    let Some(mm) = guard.as_ref() else {
        return;
    };
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    IntersectClipRect(dc, rc.left, rc.top, rc.right, rc.bottom);
    let window = input.recording.nav.zoom.projection().map(|q| q.window(mm));
    // While resizing or awaiting a newer frame, only the overview is valid.
    if let Some(detail) = mm.detail.as_ref().filter(|d| Some(d.window) == window) {
        let [width, height] = detail.window.size;
        let left = dst_rc.left + detail.window.offset[0] as i32;
        let top = dst_rc.top + detail.window.offset[1] as i32;
        preview::paint_stretched(
            dc,
            RECT {
                left,
                top,
                right: left + width as i32,
                bottom: top + height as i32,
            },
            &Image {
                width,
                height,
                pixels: detail.pixels.clone(),
            },
        );
    } else if let Ok(mut img) = preview::export_preview(
        Image {
            width: mm.image.width,
            height: mm.image.height,
            pixels: mm.image.pixels.clone(),
        },
        false,
    ) {
        if mm.has_holes
            && input.recording.panoramic_prefs().crop_mode
                == PanoramicCropMode::FullEnvelopeBackgroundFill
        {
            let bg = mm.sampled_background();
            if let Some(dst) = img.pixels.as_mut_unique() {
                for (p, orig) in dst.chunks_exact_mut(4).zip(mm.image.pixels.chunks_exact(4)) {
                    if orig[3] == 0 {
                        p[..3].copy_from_slice(&bg);
                    }
                }
            }
        }
        preview::paint_stretched(dc, dst_rc, &img);
    }
    let trim = &input.recording.trim;
    if trim.active.get() {
        trim::paint::mask(dc, rc, crop, active);
    } else {
        viewfinder(dc, active, input.recording.nav.dragging());
    }

    if mm.sticky_detected && !trim.active.get() {
        let badge = RECT {
            left: rc.right - px(20, dpi),
            top: rc.top + px(4, dpi),
            right: rc.right - px(4, dpi),
            bottom: rc.top + px(20, dpi),
        };
        let style = theme.style(Face::Segment { selected: true }, Interaction::Idle, false);
        aa::rounded(dc, badge, px(3, dpi), style.fill, style.ink);
        draw_icon(
            dc,
            aa::inset(badge, px(2, dpi)),
            SidecarIcon::Sticky,
            style.ink,
            style.fill,
        );
    }
    dashed(dc, crop, rc);
    let _ = RestoreDC(dc, saved);
    if trim.active.get() {
        trim::paint::handles(dc, rc, crop, trim, dpi, theme.colors().accent);
    }
}

/// Paint bottom `26 DIP` pure numeric telemetry strip: `{W}×{H}   {cov}%   [stack] {frames}`.
pub(in crate::desktop::capture_input::long_capture_dialog) unsafe fn paint_telemetry_strip(
    dc: HDC,
    rc: RECT,
    input: &Input,
    font: HGDIOBJ,
    colors: &neuro_mini_ui::theme::Colors,
    dpi: u32,
) {
    aa::fill(dc, rc, colors.panel);
    aa::fill(
        dc,
        RECT {
            bottom: rc.top + 1,
            ..rc
        },
        colors.line,
    );
    let snap = input.job.borrow().snapshot();
    let (w, h, cov, frames) = if let Some(mm) = input.recording.minimap.borrow().as_ref() {
        let (_, _, w, h) = mm.effective_output_rect(
            input.recording.panoramic_prefs().crop_mode,
            input.recording.trim.manual.get(),
        );
        (w, h, mm.coverage_pct, mm.frame_count)
    } else if let Some(p) = snap.panoramic {
        (
            p.envelope_size.0,
            p.envelope_size.1,
            p.coverage_pct,
            snap.frame_count,
        )
    } else {
        let r = input.movement.region();
        (r.width as u32, r.height as u32, 100, snap.frame_count)
    };
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, bgr(colors.text));
    let pending = input
        .recording
        .minimap
        .borrow()
        .as_ref()
        .is_some_and(|m| m.exposure.pending > 0);
    let flag = if pending { " !" } else { "" };
    let mut left_txt: Vec<u16> = format!("{w}×{h}").encode_utf16().collect();
    let mut coverage: Vec<u16> = format!("  {cov}%{flag}").encode_utf16().collect();
    // The count grows with both the actual dialog font and the number of frames.
    let mut count_txt: Vec<u16> = format!("{frames}").encode_utf16().collect();
    let mut size = SIZE::default();
    let measured = GetTextExtentPoint32W(dc, &count_txt, &mut size).as_bool();
    let count_width = if measured {
        size.cx
    } else {
        px(9, dpi) * count_txt.len() as i32
    };
    let mut rrc = RECT {
        left: rc.right - px(8, dpi) - count_width.max(px(16, dpi)),
        right: rc.right - px(8, dpi),
        ..rc
    };
    let end = rrc.left - px(3, dpi);
    let y = (rc.top + rc.bottom - px(16, dpi)) / 2;
    let icon_rc = RECT {
        left: end - px(16, dpi),
        top: y,
        right: end,
        bottom: y + px(16, dpi),
    };
    let mut lrc = RECT {
        left: rc.left + px(8, dpi),
        right: icon_rc.left - px(4, dpi),
        ..rc
    };
    if !input.recording.trim.manual.get().is_empty() {
        SetTextColor(dc, bgr(colors.accent));
    }
    DrawTextW(
        dc,
        &mut left_txt,
        &mut lrc,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    if GetTextExtentPoint32W(dc, &left_txt, &mut size).as_bool() {
        lrc.left += size.cx;
        SetTextColor(dc, bgr(colors.muted));
        if lrc.left < lrc.right {
            DrawTextW(
                dc,
                &mut coverage,
                &mut lrc,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }
    SetTextColor(dc, bgr(colors.text));
    draw_icon(
        dc,
        icon_rc,
        SidecarIcon::StackFrames,
        colors.muted,
        colors.panel,
    );
    DrawTextW(
        dc,
        &mut count_txt,
        &mut rrc,
        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    SelectObject(dc, old);
}

#[allow(clippy::too_many_arguments)]
pub(in crate::desktop::capture_input::long_capture_dialog::overlay) unsafe fn paint_content(
    hwnd: HWND,
    dc: HDC,
    preview_rect: RECT,
    width: i32,
    height: i32,
    header: i32,
    edge: i32,
    bottom: i32,
    dpi: u32,
    theme: Graphite,
    input: &Input,
    image: Option<&Image>,
) {
    let colors = theme.colors();
    let font_obj = HGDIOBJ(SendMessageW(hwnd, WM_GETFONT, None, None).0 as *mut _);
    if input.recording.has_panoramic() {
        let x = input.recording.nav.zoom.strip().left;
        let rail = theme.style(Face::SegmentRail, Interaction::Idle, false);
        aa::rounded(
            dc,
            RECT {
                left: x + px(8, dpi),
                right: x + px(120, dpi),
                top: px(5, dpi),
                bottom: px(35, dpi),
            },
            px(6, dpi),
            rail.fill,
            rail.edge,
        );
        let y = px(66, dpi);
        aa::fill(
            dc,
            RECT {
                left: 0,
                right: width,
                top: y,
                bottom: y + 1,
            },
            colors.line,
        );
        input.recording.nav.zoom.paint(dc, font_obj, colors);
        paint_minimap(dc, preview_rect, input, theme, dpi);
        let strip = RECT {
            top: bottom + edge,
            bottom: height,
            ..input.recording.nav.zoom.strip()
        };
        let mut status = [0u16; 256];
        let length = GetDlgItemTextW(hwnd, 103, &mut status) as usize;
        if length == 0
            || status[..length]
                .iter()
                .copied()
                .eq(tr("long-capture-recording").encode_utf16())
        {
            paint_telemetry_strip(dc, strip, input, font_obj, colors, dpi);
        } else {
            let old = SelectObject(dc, font_obj);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, bgr(colors.accent));
            let mut rc = RECT {
                left: strip.left + px(6, dpi),
                right: strip.right - px(6, dpi),
                ..strip
            };
            DrawTextW(
                dc,
                &mut status[..length],
                &mut rc,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(dc, old);
        }
        return;
    }
    SetDCBrushColor(dc, bgr(colors.control));
    preview::paint_on(
        &DRAWITEMSTRUCT {
            hDC: dc,
            rcItem: preview_rect,
            ..Default::default()
        },
        image,
        HBRUSH(GetStockObject(DC_BRUSH).0),
    );
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, bgr(colors.text));
    let old = SelectObject(dc, font_obj);
    let mut text: Vec<u16> = crate::ui_text::text("long-capture-preview-help")
        .encode_utf16()
        .collect();
    let mut help_rc = RECT {
        left: 4,
        top: 3,
        right: width - 4,
        bottom: (22 * dpi as i32) / 96,
    };
    DrawTextW(
        dc,
        &mut text,
        &mut help_rc,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let mut status = [0u16; 256];
    let length = GetDlgItemTextW(hwnd, 103, &mut status) as usize;
    let mut status_rc = RECT {
        left: 4,
        top: (23 * dpi as i32) / 96,
        right: width - 4,
        bottom: header,
    };
    DrawTextW(
        dc,
        &mut status[..length],
        &mut status_rc,
        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    SelectObject(dc, old);
}
