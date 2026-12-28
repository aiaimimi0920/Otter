//! Group preview cards keep user image and group swatches separate from chrome.
use super::*;
pub(super) unsafe fn draw_card(
    dc: HDC,
    m: &GroupModel,
    pin_idx: usize,
    b: RECT,
    r: i32,
    ui: HGDIOBJ,
    badge: HGDIOBJ,
) {
    let theme = strip_theme::current();
    let c = theme.colors();
    let pin = &m.snapshot.pins[pin_idx];
    let hot_card = matches!(
        m.hot,
        Some(GroupHit::Card(h) | GroupHit::RemovePin(h)) if h == pin_idx
    );
    let body = if hot_card { c.hot } else { c.panel };
    let border = if hot_card { c.scroll } else { c.line };
    rounded(dc, b, r, body, border);
    let pad = m.px(5);
    let well = rect(
        b.left + pad,
        b.top + pad,
        b.right - pad,
        b.bottom - m.px(20),
    );
    fill(dc, well, c.background);
    if let Some(thumb) = &pin.thumb {
        let _ = crate::image_thumbnail::draw::draw(dc, well, thumb, bgr(c.background).0);
    } else if pin.is_live {
        let badge_w = m.px(42);
        let badge_h = m.px(17);
        let cx = (well.left + well.right) / 2;
        let cy = (well.top + well.bottom) / 2;
        let pill = rect(
            cx - badge_w / 2,
            cy - badge_h / 2,
            cx + badge_w / 2,
            cy + badge_h / 2,
        );
        let success = Feedback::Success.ink(theme);
        rounded(dc, pill, m.px(4), c.control, success);
        draw_text(dc, badge, pill, "LIVE", success, DT_CENTER);
    }
    let caption = if pin.width > 0 && pin.height > 0 {
        if pin.is_live {
            format!("LIVE · {}×{}", pin.width, pin.height)
        } else {
            format!("{}×{}", pin.width, pin.height)
        }
    } else if pin.is_live {
        "LIVE".into()
    } else {
        String::new()
    };
    let mut cap_rc = rect(b.left + pad, well.bottom, b.right - pad, b.bottom - m.px(1));
    if m.is_preview_all() || m.preview_selected.len() > 1 {
        if let Some(col) = pin.group_color {
            let dot = m.px(5).max(4);
            let cy = (cap_rc.top + cap_rc.bottom) / 2;
            draw_dot(dc, b.left + pad + m.px(2) + dot / 2, cy, dot, col);
            cap_rc.left += dot + m.px(4);
        }
    }
    draw_text(dc, ui, cap_rc, &caption, c.text, DT_CENTER);
    if hot_card {
        if let Some(rc) = m.card_remove_button(b, pin_idx) {
            let hot = m.hot == Some(GroupHit::RemovePin(pin_idx));
            let danger = Feedback::Danger.ink(theme);
            let (bg, bd) = if hot {
                (c.hot, danger)
            } else {
                (c.low, c.edge)
            };
            rounded(dc, rc, m.px(4), bg, bd);
            draw_text(dc, badge, rc, "×", danger, DT_CENTER);
        }
    }
}
