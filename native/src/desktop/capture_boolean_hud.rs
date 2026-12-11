//! Boolean selector labels, localized gap control and DPI-cached GDI font state.
use super::*;
use otter_core::capture_boolean_region::GapFill;
use std::cell::RefCell;

struct CachedHudFont {
    dpi: u32,
    font: HFONT,
}

impl Drop for CachedHudFont {
    fn drop(&mut self) {
        if !self.font.is_invalid() {
            unsafe {
                let _ = DeleteObject(HGDIOBJ(self.font.0));
            }
        }
    }
}

thread_local! {
    static HUD_FONT: RefCell<CachedHudFont> = const {
        RefCell::new(CachedHudFont {
            dpi: 0,
            font: HFONT(std::ptr::null_mut()),
        })
    };
}

unsafe fn hud_font(dpi: u32) -> HGDIOBJ {
    let s = |v: i32| (v * dpi as i32 + 48) / 96;
    HUD_FONT.with(|slot| {
        let mut entry = slot.borrow_mut();
        if entry.dpi != dpi || entry.font.is_invalid() {
            if !entry.font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(entry.font.0));
            }
            entry.dpi = dpi;
            entry.font = CreateFontW(
                -s(11),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
                w!("Microsoft YaHei UI"),
            );
        }
        HGDIOBJ(entry.font.0)
    })
}

struct DcGuard(HDC, i32);
impl Drop for DcGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = RestoreDC(self.0, self.1);
        }
    }
}

unsafe fn badge(
    dc: HDC,
    mut rc: RECT,
    text: &str,
    c: Option<(COLORREF, COLORREF, COLORREF)>,
) -> i32 {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    let Some((bg, border, fg)) = c else {
        let _ = DrawTextW(
            dc,
            &mut u,
            &mut rc,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        return rc.right - rc.left;
    };
    let _ = fill(dc, rc, bg);
    let _ = FrameRect(dc, &rc, solid_brush(dc, border));
    SetTextColor(dc, fg);
    let _ = DrawTextW(
        dc,
        &mut u,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    0
}

pub(super) unsafe fn labels(
    dc: HDC,
    client: RECT,
    dpi: u32,
    bounds: Option<[i32; 4]>,
    gap: GapFill,
    unions: usize,
    subs: usize,
    alt_preview: Option<(
        otter_core::capture_boolean_region::BooleanOp,
        RECT,
        COLORREF,
    )>,
    preset_suffix: Option<&str>,
) -> Result<RECT> {
    let s = |v: i32| (v * dpi as i32 + 48) / 96;
    use otter_core::capture_boolean_region::BooleanOp;
    let font = hud_font(dpi);
    let saved = SaveDC(dc);
    if saved == 0 {
        return Err(Error::from_win32());
    }
    let _dc_guard = DcGuard(dc, saved);
    if !font.is_invalid() {
        let _ = SelectObject(dc, font);
    }
    SetBkMode(dc, TRANSPARENT);
    if let Some([l, t, r, b]) = bounds {
        let mut txt = if subs > 0 || unions > 1 {
            format!("{} x {} px  (+{unions}/-{subs})", r - l, b - t)
        } else {
            format!("{} x {} px", r - l, b - t)
        };
        if let Some(suffix) = preset_suffix {
            txt.push_str("  ");
            txt.push_str(suffix);
        }
        let bw = badge(dc, RECT::default(), &txt, None) + s(16);
        let bx = l.clamp(client.left, (client.right - bw - s(4)).max(client.left));
        let by = if t - s(28) >= client.top {
            t - s(28)
        } else {
            (t + s(6)).min((client.bottom - s(24)).max(client.top))
        };
        let rc = RECT {
            left: bx,
            top: by,
            right: bx + bw,
            bottom: by + s(24),
        };
        badge(dc, rc, &txt, Some((PANEL, SIGNAL, SIGNAL)));
    }
    if let Some((op, r, color)) = alt_preview {
        let tag = match op {
            BooleanOp::Subtract => crate::ui_text::text("capture-alt-cutout"),
            BooleanOp::Union => crate::ui_text::text("capture-alt-add"),
        };
        let tw = badge(dc, RECT::default(), tag, None);
        let ty = if r.top - s(24) >= client.top {
            r.top - s(24)
        } else {
            r.top + s(4)
        };
        let rc = RECT {
            left: r.left,
            top: ty,
            right: r.left + tw + s(14),
            bottom: ty + s(22),
        };
        badge(dc, rc, tag, Some((PANEL, color, color)));
    }
    let gap_label = match gap {
        GapFill::Transparent => crate::ui_text::text("capture-gap-transparent"),
        GapFill::White => crate::ui_text::text("capture-gap-white"),
        GapFill::DarkSlate => crate::ui_text::text("capture-gap-dark"),
    };
    let hud_full = format!(
        "{}  |  {}",
        crate::ui_text::text("capture-tab-hint"),
        crate::ui_text::format("capture-boolean-hud", &[("gap", gap_label.into())]),
    );
    let max_w = (client.right - client.left).max(0);
    let full_w = badge(dc, RECT::default(), &hud_full, None);
    let compact = full_w + s(22) > max_w;
    let hud = if compact {
        format!("G: {gap_label}")
    } else {
        hud_full
    };
    let tw = if compact {
        badge(dc, RECT::default(), &hud, None)
    } else {
        full_w
    };
    let (cw, ch) = (
        (tw + s(22)).min(max_w),
        s(28).min(client.bottom - client.top),
    );
    let (cx, cy) = match bounds {
        Some([l, t, _, b]) => (
            l.clamp(client.left, client.right - cw),
            if b + s(8) + ch <= client.bottom {
                b + s(8)
            } else if t - s(8) - ch >= client.top {
                t - s(8) - ch
            } else {
                (client.bottom - ch - s(16)).max(client.top)
            },
        ),
        None => (
            (client.left + client.right - cw) / 2,
            (client.bottom - ch - s(16)).max(client.top),
        ),
    };
    let cap = RECT {
        left: cx,
        top: cy,
        right: cx + cw,
        bottom: cy + ch,
    };
    badge(dc, cap, &hud, Some((PANEL, BORDER_CAPSULE, INK)));
    if compact {
        return Ok(cap);
    }
    let Some(gap_at) = hud.find(gap_label) else {
        return Ok(cap);
    };
    let start = hud[..gap_at].rfind('·').map_or(0, |i| i + '·'.len_utf8());
    let end = hud[gap_at..].find('·').map_or(hud.len(), |i| gap_at + i);
    let left = cx + (cw - tw) / 2;
    Ok(RECT {
        left: left + badge(dc, RECT::default(), hud[..start].trim_end(), None),
        right: left + badge(dc, RECT::default(), hud[..end].trim_end(), None),
        ..cap
    })
}
