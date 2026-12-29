//! Fixed header, color chips, scroll indicator and footer for the history viewport.
use super::{
    card_paint::{draw_text, CardContext},
    grid,
    layout::{rect, Metrics},
    *,
};
use crate::desktop::{
    modal_shell::{aa, bgr},
    strip_theme,
};
use neuro_mini_ui::theme::{Face, Feedback, Interaction};

pub(super) unsafe fn draw_colors(
    dc: HDC,
    data: &crate::capture_history::Data,
    slots: &[usize],
    ctx: &CardContext<'_>,
    scroll: i32,
) -> Option<(RECT, String)> {
    if slots.is_empty() {
        return None;
    }
    let radius = ctx.metrics.scale(6);
    let c = strip_theme::current().colors();
    let mut hovered_tip: Option<(RECT, String)> = None;
    for (rank, &slot) in slots.iter().enumerate() {
        let Some(entry) = data.colors.get(slot) else {
            continue;
        };
        let chip = ctx.metrics.color_rect(rank, scroll);
        if chip.bottom <= ctx.metrics.header_bottom || chip.top >= ctx.metrics.footer_top {
            continue;
        }
        let rgb =
            (u32::from(entry.rgb.r) << 16) | (u32::from(entry.rgb.g) << 8) | u32::from(entry.rgb.b);
        let hot = ctx.hover == Some(grid::Hit::Color(rank));
        let border = if ctx.focus == grid::Focus::Color(rank) {
            c.accent
        } else if hot {
            c.text
        } else {
            c.edge
        };
        aa::rounded(dc, chip, radius, rgb, border);
        if hot {
            hovered_tip = Some((chip, entry.hex.to_ascii_uppercase()));
        }
    }
    hovered_tip
}

pub(super) unsafe fn draw_hover_overlay(
    dc: HDC,
    m: &Metrics,
    badge_font: HFONT,
    lang: crate::ui_text::DisplayLanguage,
    color_tip: Option<(RECT, String)>,
    recap_tip: Option<RECT>,
) {
    let c = strip_theme::current().colors();
    if let Some((chip, hex)) = color_tip {
        let (w, h, gap) = (m.scale(66), m.scale(20), m.scale(4));
        let min = m.margin.min((m.client.right - w).max(0));
        let left =
            ((chip.left + chip.right - w) / 2).clamp(min, (m.client.right - w - m.margin).max(min));
        let top = if chip.bottom + gap + h > m.client.bottom - m.scale(2) {
            (chip.top - gap - h).max(m.scale(2))
        } else {
            chip.bottom.max(m.header_bottom) + gap
        };
        let pill = rect(left, top, left + w, top + h);
        aa::rounded(dc, pill, h / 2, c.panel, c.edge);
        draw_text(dc, badge_font, pill, &hex, c.text, DT_CENTER);
    } else if let Some(rec) = recap_tip {
        let (tw, th) = (m.scale(104), m.scale(20));
        let min = m.margin.min((m.client.right - tw).max(0));
        let left = (rec.right - tw).clamp(min, (m.client.right - tw - 4).max(min));
        let top = (rec.top - th - m.scale(3)).max(m.scale(2));
        let pill = rect(left, top, left + tw, top + th);
        aa::rounded(dc, pill, th / 2, c.panel, c.edge);
        let tip = crate::ui_text::text_for(lang, "capture-history-recapture");
        draw_text(dc, badge_font, pill, tip, c.text, DT_CENTER);
    }
}

pub(super) unsafe fn draw_header(dc: HDC, m: &Metrics, search_focused: bool) {
    let c = strip_theme::current().colors();
    aa::fill(dc, rect(0, 0, m.client.right, m.header_bottom), c.panel);
    let border = if search_focused { c.accent } else { c.edge };
    let slot = m.search_slot();
    aa::rounded(dc, slot, m.scale(6), c.field, border);
    let x = slot.left + m.scale(12);
    let y = (slot.top + slot.bottom) / 2 - m.scale(1);
    let r = m.scale(5);
    let lens = rect(x - r, y - r, x + r, y + r);
    aa::rounded(dc, lens, r, c.field, c.muted);
    let pen = SelectObject(dc, GetStockObject(DC_PEN));
    let ink = SetDCPenColor(dc, bgr(c.muted));
    let _ = MoveToEx(dc, x + m.scale(3), y + m.scale(3), None);
    let _ = LineTo(dc, x + m.scale(8), y + m.scale(8));
    SetDCPenColor(dc, ink);
    SelectObject(dc, pen);
    aa::fill(
        dc,
        rect(0, m.header_bottom - 1, m.client.right, m.header_bottom),
        c.line,
    );
}

pub(super) unsafe fn draw_footer(
    dc: HDC,
    state: &State,
    m: &Metrics,
    ui_font: HFONT,
    badge_font: HFONT,
    selected: &[Arc<()>],
    hover: Option<grid::Hit>,
) {
    if m.footer_top >= m.client.bottom {
        return;
    }
    let t = strip_theme::current();
    let c = t.colors();
    aa::fill(
        dc,
        rect(0, m.footer_top, m.client.right, m.client.bottom),
        c.panel,
    );
    aa::fill(
        dc,
        rect(0, m.footer_top, m.client.right, m.footer_top + 1),
        c.line,
    );
    let lang = state.language.get();
    if selected.len() >= 2 {
        let available = grid_nav::batch_ready(state, selected);
        let (summary_key, batch_key, paste_key) = if state.library.is_some() {
            ("tray-selected", state.page().batch(), state.page().paste())
        } else {
            (
                "capture-history-selected-bar",
                "capture-history-copy-files",
                "capture-action-pin",
            )
        };
        let summary = crate::ui_text::format_for1(lang, summary_key, "count", selected.len());
        draw_text(
            dc,
            ui_font,
            m.footer_text(true),
            &summary,
            c.text,
            DT_LEFT | DT_WORDBREAK,
        );
        for (copy, hit, key) in [
            (true, grid::Hit::FooterCopy, batch_key),
            (false, grid::Hit::FooterPin, paste_key),
        ] {
            let button = m.footer_button(copy);
            let action = if copy { Face::Secondary } else { Face::Primary };
            let interaction = if !available {
                Interaction::Disabled
            } else if hover == Some(hit) {
                Interaction::Hover
            } else {
                Interaction::Idle
            };
            let p = t.style(action, interaction, false);
            if button.left < button.right {
                aa::rounded(dc, button, m.scale(4), p.fill, p.edge);
                draw_text(
                    dc,
                    badge_font,
                    button,
                    crate::ui_text::text_for(lang, key),
                    p.ink,
                    DT_CENTER,
                );
            }
        }
        return;
    }
    let status = state.status.borrow().clone();
    if !status.is_empty() {
        draw_text(
            dc,
            ui_font,
            m.footer_text(false),
            &status,
            Feedback::Danger.ink(t),
            DT_CENTER | DT_WORDBREAK,
        );
    }
}

pub(super) unsafe fn draw_scrollbar(
    dc: HDC,
    m: &Metrics,
    scroll: i32,
    dragging: bool,
    hovered: bool,
) {
    if let Some(thumb) = m.scrollbar_thumb(scroll) {
        let c = strip_theme::current().colors();
        let color = if dragging {
            c.accent
        } else if hovered {
            c.muted
        } else {
            c.scroll
        };
        aa::rounded(dc, thumb, (thumb.right - thumb.left) / 2, color, color);
    }
}
