//! Fixed header, color chips, scroll indicator and footer for the history viewport.
use super::{
    card_paint::{draw_text, CardContext, BTN_BORDER, CAPSULE_BG},
    grid,
    layout::{rect, Metrics},
    *,
};
use crate::desktop::modal_shell;

const HEADER_BG: u32 = modal_shell::BG_HEADER;
const DIVIDER: u32 = modal_shell::BORDER_CARD;
const SLOT_BORDER: u32 = modal_shell::BORDER_FIELD;
const SCROLL_THUMB: u32 = 0x363F4E;
const COPY_BTN_BG: u32 = 0x1D232D;
const COPY_BTN_HOVER: u32 = 0x262E3B;
const PIN_BTN_HOVER: u32 = 0xE3FF63;
const PIN_BTN_INK: u32 = 0x10140C;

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
            modal_shell::accent()
        } else if hot {
            0xF8FAFC
        } else {
            modal_shell::BORDER_FIELD
        };
        modal_shell::aa::rounded(dc, chip, radius, rgb, border);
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
        modal_shell::aa::rounded(dc, pill, h / 2, CAPSULE_BG, BTN_BORDER);
        draw_text(
            dc,
            badge_font,
            pill,
            &hex,
            modal_shell::text_main(),
            DT_CENTER,
        );
    } else if let Some(rec) = recap_tip {
        let (tw, th) = (m.scale(104), m.scale(20));
        let min = m.margin.min((m.client.right - tw).max(0));
        let left = (rec.right - tw).clamp(min, (m.client.right - tw - 4).max(min));
        let top = (rec.top - th - m.scale(3)).max(m.scale(2));
        let pill = rect(left, top, left + tw, top + th);
        modal_shell::aa::rounded(dc, pill, th / 2, CAPSULE_BG, BTN_BORDER);
        let tip = crate::ui_text::text_for(lang, "capture-history-recapture");
        draw_text(
            dc,
            badge_font,
            pill,
            tip,
            modal_shell::text_main(),
            DT_CENTER,
        );
    }
}

pub(super) unsafe fn draw_header(dc: HDC, m: &Metrics, search_focused: bool) {
    modal_shell::aa::fill(dc, rect(0, 0, m.client.right, m.header_bottom), HEADER_BG);
    let border = if search_focused {
        modal_shell::accent()
    } else {
        SLOT_BORDER
    };
    modal_shell::aa::rounded(
        dc,
        m.search_slot(),
        m.scale(6),
        modal_shell::bg_field(),
        border,
    );
    modal_shell::aa::fill(
        dc,
        rect(0, m.header_bottom - 1, m.client.right, m.header_bottom),
        DIVIDER,
    );
}

pub(super) unsafe fn draw_footer(
    dc: HDC,
    state: &State,
    m: &Metrics,
    ui_font: HFONT,
    badge_font: HFONT,
    selected: usize,
    hover: Option<grid::Hit>,
) {
    if m.footer_top >= m.client.bottom {
        return;
    }
    modal_shell::aa::fill(
        dc,
        rect(0, m.footer_top, m.client.right, m.client.bottom),
        modal_shell::BG_FOOTER,
    );
    modal_shell::aa::fill(
        dc,
        rect(0, m.footer_top, m.client.right, m.footer_top + 1),
        DIVIDER,
    );
    let lang = state.language.get();
    if selected >= 2 {
        let copy_rc = m.footer_button(true);
        let text_rc = rect(
            m.margin,
            m.footer_top,
            (copy_rc.left - m.scale(8)).max(m.margin),
            m.client.bottom,
        );
        let summary =
            crate::ui_text::format_for1(lang, "capture-history-selected-bar", "count", selected);
        draw_text(
            dc,
            ui_font,
            text_rc,
            &summary,
            modal_shell::text_main(),
            DT_LEFT,
        );
        for (copy, hit, key) in [
            (true, grid::Hit::FooterCopy, "capture-history-copy-files"),
            (false, grid::Hit::FooterPin, "capture-action-pin"),
        ] {
            let button = m.footer_button(copy);
            let hot = hover == Some(hit);
            let (bg, border, ink) = if copy {
                (
                    if hot { COPY_BTN_HOVER } else { COPY_BTN_BG },
                    if hot { 0x455064 } else { SLOT_BORDER },
                    modal_shell::text_main(),
                )
            } else {
                let fill = if hot {
                    PIN_BTN_HOVER
                } else {
                    modal_shell::accent()
                };
                (fill, fill, PIN_BTN_INK)
            };
            if button.left < button.right {
                modal_shell::aa::rounded(dc, button, m.scale(4), bg, border);
                draw_text(
                    dc,
                    badge_font,
                    button,
                    crate::ui_text::text_for(lang, key),
                    ink,
                    DT_CENTER,
                );
            }
        }
        return;
    }
    let status = state.status.borrow().clone();
    if !status.is_empty() {
        let rc = rect(
            m.margin,
            m.footer_top,
            m.client.right - m.margin,
            m.client.bottom,
        );
        draw_text(dc, ui_font, rc, &status, 0xF87171, DT_CENTER);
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
        let color = if dragging {
            0xD9FF38
        } else if hovered {
            0x5B6980
        } else {
            SCROLL_THUMB
        };
        modal_shell::aa::rounded(dc, thumb, (thumb.right - thumb.left) / 2, color, color);
    }
}
