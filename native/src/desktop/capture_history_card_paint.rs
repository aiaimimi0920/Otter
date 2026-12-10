//! Modern dark rounded card, compact color swatch, and hover/focus micro-button rendering.
use super::{
    grid,
    layout::{rect, Metrics},
    *,
};
use crate::desktop::modal_shell;

const CARD_HOVER: u32 = 0x202736;
const CARD_SELECTED_BORDER: u32 = 0x2563EB;
const CARD_HOVER_BORDER: u32 = 0x45536B;
const BTN_DARK: u32 = 0x161D2B;
const BTN_DELETE_HOVER: u32 = 0xDC2626;
const BTN_RECAP_HOVER: u32 = 0x2563EB;
pub(super) const BTN_BORDER: u32 = 0x334155;
pub(super) const CAPSULE_BG: u32 = 0x0F172A;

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
    let old = SelectObject(dc, font.into());
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, modal_shell::bgr(rgb));
    let mut units: Vec<u16> = text.encode_utf16().collect();
    DrawTextW(
        dc,
        &mut units,
        &mut rc,
        align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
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
    let body = if hot || order.is_some() {
        CARD_HOVER
    } else {
        modal_shell::BG_CARD
    };
    let border = if order.is_some() {
        CARD_SELECTED_BORDER
    } else if focused {
        modal_shell::accent()
    } else if hot {
        CARD_HOVER_BORDER
    } else {
        modal_shell::BORDER_CARD
    };
    modal_shell::aa::rounded(dc, card, m.scale(8), body, border);
    let pad = m.scale(5);
    let thumb = rect(
        card.left + pad,
        card.top + pad,
        card.right - pad,
        card.bottom - m.scale(22),
    );
    if let Some(p) = preview {
        let _ = crate::image_thumbnail::draw::draw(dc, thumb, &p.small, modal_shell::bgr(body).0);
    }
    let caption = rect(
        card.left + pad,
        thumb.bottom,
        card.right - pad,
        card.bottom - m.scale(2),
    );
    let fg = if preview.is_some() {
        modal_shell::text_main()
    } else {
        modal_shell::text_muted()
    };
    draw_text(
        dc,
        ctx.font,
        caption,
        &format!("{}×{}", shot.width, shot.height),
        fg,
        DT_CENTER,
    );
    if let Some(num) = order {
        let badge = m.scale(19);
        let pill = rect(
            card.left + pad,
            card.top + pad,
            card.left + pad + badge,
            card.top + pad + badge,
        );
        modal_shell::aa::rounded(dc, pill, badge / 2, CARD_SELECTED_BORDER, 0x93C5FD);
        draw_text(
            dc,
            ctx.badge_font,
            pill,
            &num.to_string(),
            0xFFFFFF,
            DT_CENTER,
        );
    }
    let mut recap_tip = None;
    if hot || focused {
        let del = m.delete_rect(card);
        let del_hot = ctx.hover == Some(grid::Hit::CardDelete(rank));
        let del_bg = if del_hot { BTN_DELETE_HOVER } else { BTN_DARK };
        modal_shell::aa::rounded(dc, del, m.scale(5), del_bg, BTN_BORDER);
        draw_cross(dc, del, if del_hot { 0xFFFFFF } else { 0xF87171 });
        if shot.region.is_some() {
            let rec = m.recapture_rect(card);
            let rec_hot = ctx.hover == Some(grid::Hit::CardRecapture(rank));
            let rec_bg = if rec_hot { BTN_RECAP_HOVER } else { BTN_DARK };
            modal_shell::aa::rounded(dc, rec, m.scale(5), rec_bg, BTN_BORDER);
            draw_crosshair(dc, rec, if rec_hot { 0xFFFFFF } else { 0x60A5FA });
            if rec_hot {
                recap_tip = Some(rec);
            }
        }
    }
    recap_tip
}

unsafe fn draw_cross(dc: HDC, rc: RECT, rgb: u32) {
    let pen = CreatePen(PS_SOLID, 1, modal_shell::bgr(rgb));
    let old = SelectObject(dc, pen.into());
    let (cx, cy) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    let d = ((rc.right - rc.left) / 4).max(3);
    let _ = MoveToEx(dc, cx - d, cy - d, None);
    let _ = LineTo(dc, cx + d + 1, cy + d + 1);
    let _ = MoveToEx(dc, cx + d, cy - d, None);
    let _ = LineTo(dc, cx - d - 1, cy + d + 1);
    let _ = SelectObject(dc, old);
    let _ = DeleteObject(pen.into());
}

unsafe fn draw_crosshair(dc: HDC, rc: RECT, rgb: u32) {
    let pen = CreatePen(PS_SOLID, 1, modal_shell::bgr(rgb));
    let old_pen = SelectObject(dc, pen.into());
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
    let _ = SelectObject(dc, old_pen);
    let _ = DeleteObject(pen.into());
}
