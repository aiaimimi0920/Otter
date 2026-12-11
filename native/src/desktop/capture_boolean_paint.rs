//! Three-layer boolean selection visuals: dim_hwnd RGN_DIFF cutout, merged signal contour, 8 outer handles, and HUD capsule.
use super::{boolean_ctrl::Drag, *};
use otter_core::capture_boolean_region::BooleanOp;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

const SIGNAL: COLORREF = COLORREF(0x0038FFD9);
const BBOX_DASH: COLORREF = COLORREF(0x00756358);
const BORDER_CAPSULE: COLORREF = COLORREF(0x00372D28);
const CORAL: COLORREF = COLORREF(0x007171F8);
const PANEL: COLORREF = COLORREF(0x00110C09);
const INK: COLORREF = COLORREF(0x00EFF8F7);
#[path = "capture_boolean_hud.rs"]
mod hud;
pub(super) struct OwnedGdi(pub(super) HGDIOBJ);
impl Drop for OwnedGdi {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0);
        }
    }
}
unsafe fn solid_brush(dc: HDC, color: COLORREF) -> HBRUSH {
    SetDCBrushColor(dc, color);
    HBRUSH(GetStockObject(DC_BRUSH).0)
}

unsafe fn fill(dc: HDC, r: RECT, color: COLORREF) -> Result<()> {
    if FillRect(dc, &r, solid_brush(dc, color)) == 0 {
        return Err(Error::from_win32());
    }
    Ok(())
}

unsafe fn draw_box(
    dc: HDC,
    r: RECT,
    color: COLORREF,
    stroke: i32,
    dash: i32,
    gap: i32,
) -> Result<()> {
    for (lo, hi, edge0, edge1, horizontal) in [
        (r.left, r.right, r.top, r.bottom, true),
        (r.top, r.bottom, r.left, r.right, false),
    ] {
        for v in (lo..hi).step_by((dash + gap) as usize) {
            let end = (v + dash).min(hi);
            for (a, b) in [(edge0 - stroke, edge0), (edge1, edge1 + stroke)] {
                let (left, top, right, bottom) = if horizontal {
                    (v, a, end, b)
                } else {
                    (a, v, b, end)
                };
                fill(
                    dc,
                    RECT {
                        left,
                        top,
                        right,
                        bottom,
                    },
                    color,
                )?;
            }
        }
    }
    Ok(())
}
pub(super) unsafe fn render(
    hwnd: HWND,
    state: &Selection,
    dc: HDC,
    client: RECT,
    preset_suffix: Option<&str>,
) -> Result<()> {
    let alt = GetKeyState(VK_MENU.0 as i32) < 0;
    let (eval, gap, unions, subs, alt_preview) = {
        let (model, ctrl) = (state.model.get(), state.boolean.borrow());
        let draft = ctrl.draft(&model);
        let (u, s) = ctrl.region.steps().iter().copied().chain(draft).fold(
            (0usize, 0usize),
            |(u, s), st| {
                if st.op == BooleanOp::Union {
                    (u + 1, s)
                } else {
                    (u, s + 1)
                }
            },
        );
        let alt_preview = match ctrl.drag {
            Some(Drag::Box {
                op,
                rect: Some([left, top, right, bottom]),
                ..
            }) => Some((
                op,
                RECT {
                    left,
                    top,
                    right,
                    bottom,
                },
            )),
            _ if alt && ctrl.drag.is_none() => state
                .pointer
                .get()
                .zip(state.hover.get())
                .map(|(p, r)| (ctrl.region.smart_alt_op(p.x, p.y), r)),
            _ => None,
        };
        let Some(eval) = ctrl.preview.clone() else {
            return Ok(());
        };
        (eval, ctrl.gap, u, s, alt_preview)
    };
    let dpi = GetDpiForWindow(hwnd).clamp(96, 768);
    let s = |v: i32| (v * dpi as i32 + 48) / 96;
    let stroke = s(2).max(2);
    let half = stroke / 2;
    for &[x1, y1, x2, y2] in &eval.contour_edges {
        let rc = RECT {
            left: x1 - half,
            top: y1 - half,
            right: x2 + stroke - half,
            bottom: y2 + stroke - half,
        };
        fill(dc, rc, SIGNAL)?;
    }
    if let Some([l, t, r, b]) = eval.outer_bounds {
        let bbox = RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        };
        if eval.is_non_rectangular() {
            draw_box(dc, bbox, BBOX_DASH, s(1).max(1), s(6).max(4), s(4).max(3))?;
        }
        let hh = s(3).max(3);
        for p in crate::desktop::capture_selection::handles(bbox) {
            let hr = RECT {
                left: p.x - hh,
                top: p.y - hh,
                right: p.x + hh + 1,
                bottom: p.y + hh + 1,
            };
            fill(dc, hr, INK)?;
            let _ = FrameRect(dc, &hr, solid_brush(dc, PANEL));
        }
    }
    let mut tag = None;
    if let Some((op, r)) = alt_preview {
        let (color, g) = if op == BooleanOp::Subtract {
            (CORAL, s(4).max(3))
        } else {
            (SIGNAL, 0)
        };
        let dash = if g > 0 {
            s(6).max(4)
        } else {
            (r.right - r.left).max(r.bottom - r.top).max(1)
        };
        draw_box(dc, r, color, stroke, dash, g)?;
        tag = Some((op, r, color));
    }
    let hit = hud::labels(
        dc,
        client,
        dpi,
        eval.outer_bounds,
        gap,
        unions,
        subs,
        tag,
        preset_suffix,
    )?;
    state.boolean.borrow().gap_hit.set(Some(hit));
    Ok(())
}
