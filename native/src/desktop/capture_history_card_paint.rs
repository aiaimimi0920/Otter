//! Graphite history cards and actions. Keep preview pixels independent of the chrome palette.
use super::{
    grid,
    layout::{rect, Metrics},
    *,
};
use crate::desktop::{
    modal_shell::{self, aa},
    strip_theme,
};
use neuro_mini_ui::theme::{Face, Feedback, Interaction};

pub(super) struct CardContext<'a> {
    pub metrics: &'a Metrics,
    pub font: HFONT,
    pub badge_font: HFONT,
    pub hover: Option<grid::Hit>,
    pub focus: grid::Focus,
    pub selected: &'a [Arc<()>],
}

pub(super) unsafe fn draw_text(
    dc: HDC,
    font: HFONT,
    mut rc: RECT,
    text: &str,
    rgb: u32,
    align: DRAW_TEXT_FORMAT,
) {
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return;
    }
    let old = SelectObject(dc, font.into());
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, modal_shell::bgr(rgb));
    let mut units: Vec<u16> = text.encode_utf16().collect();
    let flags = if align.0 & DT_WORDBREAK.0 != 0 {
        // DT_VCENTER only handles single lines. Center wrapped hints using this DC's font.
        let flags = align | DT_EDITCONTROL | DT_NOPREFIX;
        let mut measured = rc;
        DrawTextW(dc, &mut units, &mut measured, flags | DT_CALCRECT);
        rc.top += (rc.bottom - rc.top - (measured.bottom - measured.top)).max(0) / 2;
        flags
    } else {
        align | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX
    };
    DrawTextW(dc, &mut units, &mut rc, flags | DT_END_ELLIPSIS);
    let _ = SelectObject(dc, old);
}

pub(super) unsafe fn draw_shot_card(
    dc: HDC,
    rank: usize,
    shot: &crate::capture_history::Screenshot,
    preview: Option<&crate::capture_history::image::Preview>,
    ctx: &CardContext<'_>,
    scroll: i32,
) -> Option<RECT> {
    let m = ctx.metrics;
    let card = m.shot_rect(rank, scroll);
    if card.bottom <= m.header_bottom || card.top >= m.footer_top {
        return None;
    }
    let order = ctx
        .selected
        .iter()
        .position(|k| Arc::ptr_eq(k, &shot.key))
        .map(|i| i + 1);
    let hot = matches!(
        ctx.hover,
        Some(grid::Hit::Card(r) | grid::Hit::CardDelete(r) | grid::Hit::CardRecapture(r)) if r == rank
    );
    let focused = ctx.focus == grid::Focus::Card(rank);
    let t = strip_theme::current();
    let c = t.colors();
    let body = if order.is_some() {
        aa::mix(c.panel, c.accent, 9, 100)
    } else if hot {
        c.hot
    } else {
        c.panel
    };
    let border = if order.is_some() || focused {
        c.accent
    } else if hot {
        c.edge
    } else {
        c.line
    };
    aa::rounded(dc, card, m.scale(6), body, border);
    let pad = m.scale(5);
    let thumb = rect(
        card.left + pad,
        card.top + pad,
        card.right - pad,
        card.bottom - m.scale(22),
    );
    if let Some(p) = preview {
        let _ = crate::image_thumbnail::draw::draw(dc, thumb, &p.small, modal_shell::bgr(body).0);
    } else {
        // A preview may still be decoding; only the owning worker can declare failure.
        aa::rounded(dc, thumb, m.scale(4), c.empty, c.line);
        let (cx, cy) = (
            (thumb.left + thumb.right) / 2,
            (thumb.top + thumb.bottom) / 2,
        );
        let r = m.scale(2);
        for x in [cx - 4 * r, cx, cx + 4 * r] {
            aa::rounded(
                dc,
                rect(x - r, cy - r, x + r, cy + r),
                r,
                c.disabled,
                c.disabled,
            );
        }
    }
    let caption = rect(
        card.left + pad,
        thumb.bottom,
        card.right - pad,
        card.bottom - m.scale(2),
    );
    let fg = if preview.is_some() {
        c.text
    } else {
        c.disabled
    };
    draw_text(
        dc,
        ctx.font,
        caption,
        &format!("{}×{}", shot.width, shot.height),
        fg,
        DT_CENTER,
    );
    if shot.vector_digest.is_some() || shot.pending_vectors.is_some() {
        let dot = m.scale(6).max(5);
        let cy = (caption.top + caption.bottom) / 2;
        let mark = rect(
            card.left + pad + m.scale(2),
            cy - dot / 2,
            card.left + pad + m.scale(2) + dot,
            cy - dot / 2 + dot,
        );
        aa::rounded(dc, mark, dot / 2, c.accent, c.accent);
    }
    if let Some(num) = order {
        let badge = m.scale(18);
        let pill = rect(
            card.left + pad,
            card.top + pad,
            card.left + pad + badge,
            card.top + pad + badge,
        );
        let p = t.style(Face::Primary, Interaction::Idle, false);
        aa::rounded(dc, pill, badge / 2, p.fill, p.edge);
        draw_text(dc, ctx.badge_font, pill, &num.to_string(), p.ink, DT_CENTER);
    }
    let mut recap_tip = None;
    if hot || focused {
        let del = m.delete_rect(card);
        let del_hot = ctx.hover == Some(grid::Hit::CardDelete(rank));
        let danger = Feedback::Danger.ink(t);
        let (del_bg, del_bd) = if del_hot {
            (aa::mix(c.panel, danger, 16, 100), danger)
        } else {
            (c.panel, c.edge)
        };
        aa::rounded(dc, del, m.scale(4), del_bg, del_bd);
        draw_cross(dc, del, danger);
        if shot.region.is_some() {
            let rec = m.recapture_rect(card);
            let rec_hot = ctx.hover == Some(grid::Hit::CardRecapture(rank));
            let (rec_bg, rec_bd) = if rec_hot {
                (aa::mix(c.panel, c.accent, 16, 100), c.accent)
            } else {
                (c.panel, c.edge)
            };
            aa::rounded(dc, rec, m.scale(4), rec_bg, rec_bd);
            draw_crosshair(dc, rec, if rec_hot { c.accent } else { c.text });
            if rec_hot {
                recap_tip = Some(rec);
            }
        }
    }
    recap_tip
}

unsafe fn draw_cross(dc: HDC, rc: RECT, rgb: u32) {
    let old = SelectObject(dc, GetStockObject(DC_PEN));
    let prev = SetDCPenColor(dc, modal_shell::bgr(rgb));
    let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    let d = ((rc.right - rc.left) / 4).max(3);
    let _ = MoveToEx(dc, cx - d, cy - d, None);
    let _ = LineTo(dc, cx + d + 1, cy + d + 1);
    let _ = MoveToEx(dc, cx + d, cy - d, None);
    let _ = LineTo(dc, cx - d - 1, cy + d + 1);
    let _ = SetDCPenColor(dc, prev);
    let _ = SelectObject(dc, old);
}

unsafe fn draw_crosshair(dc: HDC, rc: RECT, rgb: u32) {
    let old_pen = SelectObject(dc, GetStockObject(DC_PEN));
    let prev = SetDCPenColor(dc, modal_shell::bgr(rgb));
    let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
    let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    let r = ((rc.right - rc.left) / 4).max(3);
    let _ = Ellipse(dc, cx - r, cy - r, cx + r + 1, cy + r + 1);
    let t = r + 2;
    for (x0, y0, x1, y1) in [
        (cx - t, cy, cx - r + 1, cy),
        (cx + r, cy, cx + t + 1, cy),
        (cx, cy - t, cx, cy - r + 1),
        (cx, cy + r, cx, cy + t + 1),
    ] {
        let _ = MoveToEx(dc, x0, y0, None);
        let _ = LineTo(dc, x1, y1);
    }
    let _ = SelectObject(dc, old_brush);
    let _ = SetDCPenColor(dc, prev);
    let _ = SelectObject(dc, old_pen);
}
