//! The fixed icon slots have no captions. UIA and hover use the native button text.
use super::*;
use neuro_mini_ui::theme::{Face, Interaction};

fn colors(item: &DRAWITEMSTRUCT, icon: HudIcon, active: bool) -> (u32, u32, u32) {
    let state = appearance::interaction(item);
    let c = appearance::current().colors();
    if state == Interaction::Disabled {
        return (c.low, c.line, c.dim);
    }
    if icon == HudIcon::Close {
        if item.CtlID == 12 {
            return (0xD42D43, 0xD42D43, 0xFFFFFF);
        }
        let (fill, edge, _) = appearance::danger(item);
        return (fill, edge, Feedback::Danger.ink(appearance::current()));
    }
    if matches!(icon, HudIcon::Record | HudIcon::Play | HudIcon::Stop) {
        let style = appearance::button(item, Face::Primary);
        return (style.fill, style.edge, style.ink);
    }
    if active {
        return (0x232D21, 0xD9FF38, 0xD9FF38);
    }
    let style = appearance::button(item, Face::Secondary);
    (style.fill, style.edge, style.ink)
}

pub(super) unsafe fn icon_button(
    h: HWND,
    s: &Hud,
    item: &DRAWITEMSTRUCT,
    icon: HudIcon,
    active: bool,
) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        let px = |d| modal_shell::px(h, d);
        let c = appearance::current().colors();
        aa::fill(dc, item.rcItem, c.panel);
        let (fill, edge, ink) = colors(item, icon, active);
        let face = aa::inset(item.rcItem, px(1));
        aa::rounded(dc, face, px(5), fill, edge);
        let mut inner = aa::inset(face, px(3));
        let cy = (face.top + face.bottom) / 2;
        if matches!(icon, HudIcon::Mic { .. }) {
            inner.right = inner.left + inner.bottom - inner.top;
            theme::draw_vu_bars(
                h,
                dc,
                face.right - px(4),
                cy,
                s.flags.live_mix.vu(),
                active,
                s.flags.live_mix.is_mic_muted(),
            );
        }
        if matches!(icon, HudIcon::Webcam { .. }) {
            inner.left -= px(1);
            inner.right -= px(2);
        }
        draw_icon(dc, inner, icon, ink, fill);
        if matches!(icon, HudIcon::Webcam { .. }) {
            arrow(dc, face.right - px(5), face.bottom - px(5), px(3), ink);
        }
        if icon == HudIcon::More && s.more_count() != 0 {
            let n = s.more_count();
            let badge = RECT {
                left: item.rcItem.right - px(11),
                top: 0,
                right: item.rcItem.right,
                bottom: px(11),
            };
            let (bg, fg) = if s.phase() == Phase::Ready {
                (0xD9FF38, 0x10150E)
            } else {
                (c.line, c.muted)
            };
            aa::rounded(dc, badge, px(5), bg, bg);
            let old = s.ui.theme.select_badge(dc, h);
            label(dc, badge, &n.to_string(), fg, DT_CENTER);
            let _ = SelectObject(dc, old);
        }
        Ok(())
    });
}
