//! Graphite recording strip controls. Input and capture state remain with the HUD.
use super::{icons::*, *};
use neuro_mini_ui::theme::{Face, Feedback, Interaction};

pub(super) unsafe fn draw_label(
    dc: HDC,
    mut rc: RECT,
    txt: &str,
    fg: u32,
    flags: DRAW_TEXT_FORMAT,
) {
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, modal_shell::bgr(fg));
    let mut wide: Vec<u16> = txt.encode_utf16().collect();
    let align = flags | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    DrawTextW(dc, &mut wide, &mut rc, align);
}

fn slot_face(item: &DRAWITEMSTRUCT, active: bool) -> (u32, u32, u32) {
    let face = if active {
        Face::Segment { selected: true }
    } else {
        Face::Secondary
    };
    let style = appearance::button(item, face);
    (style.fill, style.edge, style.ink)
}

unsafe fn inset_slot(h: HWND, rc: RECT) -> RECT {
    modal_shell::aa::inset(rc, modal_shell::px(h, 2).max(1))
}

pub(super) unsafe fn draw_grip(h: HWND, item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, appearance::current().colors().panel);
        let (dot, gap) = (modal_shell::px(h, 2).max(2), modal_shell::px(h, 4).max(3));
        let (cx, cy) = (
            (item.rcItem.left + item.rcItem.right) / 2,
            (item.rcItem.top + item.rcItem.bottom) / 2,
        );
        for i in 0..6 {
            let left = cx - gap / 2 + (i % 2) * gap - dot / 2;
            let top = cy + (i / 2 - 1) * gap - dot / 2;
            let square = RECT {
                left,
                top,
                right: left + dot,
                bottom: top + dot,
            };
            aa::fill(dc, square, appearance::current().colors().muted);
        }
        Ok(())
    });
}

pub(super) unsafe fn draw_icon_btn(h: HWND, item: &DRAWITEMSTRUCT, icon: HudIcon, active: bool) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        let c = appearance::current().colors();
        aa::fill(dc, item.rcItem, c.panel);
        let (fill, border, ink) = if matches!(icon, HudIcon::FollowCursor { locked: true })
            && appearance::interaction(item) != Interaction::Disabled
        {
            let amber = appearance::paused();
            (aa::mix(c.panel, amber, 1, 10), amber, amber)
        } else {
            slot_face(item, active)
        };
        let face = inset_slot(h, item.rcItem);
        aa::rounded(dc, face, modal_shell::px(h, 5), fill, border);
        let inner = modal_shell::aa::inset(face, modal_shell::px(h, 2).max(2));
        let _ = draw_icon(dc, inner, icon, ink, fill);
        Ok(())
    });
}

pub(super) unsafe fn draw_fps_chip(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT, active: bool) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, appearance::current().colors().panel);
        let (fill, border, ink) = slot_face(item, active);
        let face = inset_slot(h, item.rcItem);
        aa::rounded(dc, face, modal_shell::px(h, 5), fill, border);
        let old = if active {
            s.ui.theme.select_bold(dc, h)
        } else {
            s.ui.theme.select_regular(dc, h)
        };
        let mut buf = [0u16; 16];
        let len = GetWindowTextW(item.hwndItem, &mut buf) as usize;
        let txt = String::from_utf16_lossy(&buf[..len]);
        draw_label(dc, face, &txt, ink, DT_CENTER);
        let _ = SelectObject(dc, old);
        Ok(())
    });
}

pub(super) unsafe fn draw_mic_btn(
    h: HWND,
    s: &Hud,
    item: &DRAWITEMSTRUCT,
    enabled: bool,
    muted: bool,
) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, appearance::current().colors().panel);
        let active = enabled && !muted;
        let (fill, border, ink) = slot_face(item, active);
        let face = inset_slot(h, item.rcItem);
        aa::rounded(dc, face, modal_shell::px(h, 5), fill, border);
        let pad = modal_shell::px(h, 4).max(2);
        let icon_h = (face.bottom - face.top - modal_shell::px(h, 4)).max(10);
        let icon_box = RECT {
            left: face.left + modal_shell::px(h, 1),
            top: (face.top + face.bottom - icon_h) / 2,
            right: (face.left + modal_shell::px(h, 1) + icon_h).min(face.right - pad),
            bottom: (face.top + face.bottom + icon_h) / 2,
        };
        let _ = draw_icon(dc, icon_box, HudIcon::Mic { on: active }, ink, fill);
        theme::draw_vu_bars(
            h,
            dc,
            face.right - pad,
            (face.top + face.bottom) / 2,
            s.flags.live_mix.vu(),
            enabled,
            muted,
        );
        Ok(())
    });
}

pub(super) unsafe fn draw_record_cta(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT, counting_down: bool) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, appearance::current().colors().panel);
        let face = inset_slot(h, item.rcItem);
        if counting_down {
            let (fill, border, ink) = appearance::danger(item);
            aa::rounded(dc, face, modal_shell::px(h, 5), fill, border);
            let inner = modal_shell::aa::inset(face, modal_shell::px(h, 4).max(3));
            let _ = draw_icon(dc, inner, HudIcon::Close, ink, fill);
            return Ok(());
        }
        let style = appearance::button(item, Face::Primary);
        let fg = style.ink;
        let marker = if item.itemState.0 & ODS_DISABLED.0 == 0 {
            Feedback::Danger.mark()
        } else {
            fg
        };
        aa::rounded(dc, face, modal_shell::px(h, 5), style.fill, style.edge);
        let cy = (face.top + face.bottom) / 2;
        let dot = modal_shell::px(h, 7).max(5);
        let pad = modal_shell::px(h, 7);
        aa::rounded(
            dc,
            RECT {
                left: face.left + pad,
                top: cy - dot / 2,
                right: face.left + pad + dot,
                bottom: cy + (dot + 1) / 2,
            },
            dot / 2,
            marker,
            marker,
        );
        let old = s.ui.theme.select_bold(dc, h);
        draw_label(
            dc,
            RECT {
                left: face.left + pad + dot + modal_shell::px(h, 3),
                right: face.right - modal_shell::px(h, 4),
                ..face
            },
            ui_text::text("record-start"),
            fg,
            DT_CENTER,
        );
        let _ = SelectObject(dc, old);
        Ok(())
    });
}

pub(super) unsafe fn draw_stop_cta(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, appearance::current().colors().panel);
        let face = inset_slot(h, item.rcItem);
        let (fill, red, ink) = appearance::danger(item);
        aa::rounded(dc, face, modal_shell::px(h, 5), fill, red);
        let cy = (face.top + face.bottom) / 2;
        let sq = modal_shell::px(h, 8).max(5);
        let pad = modal_shell::px(h, 7);
        let (left, top) = (face.left + pad, cy - sq / 2);
        let square = RECT {
            left,
            top,
            right: left + sq,
            bottom: top + sq,
        };
        aa::rounded(dc, square, modal_shell::px(h, 1).max(1), red, red);
        let old = s.ui.theme.select_bold(dc, h);
        draw_label(
            dc,
            RECT {
                left: face.left + pad + sq + modal_shell::px(h, 3),
                right: face.right - modal_shell::px(h, 4),
                ..face
            },
            ui_text::text("record-stop"),
            ink,
            DT_CENTER,
        );
        let _ = SelectObject(dc, old);
        Ok(())
    });
}

pub(super) unsafe fn draw_close_btn(h: HWND, item: &DRAWITEMSTRUCT, danger: bool) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, appearance::current().colors().panel);
        let face = inset_slot(h, item.rcItem);
        let (fill, border, fg) = if danger
            && matches!(
                appearance::interaction(item),
                Interaction::Hover | Interaction::Pressed
            ) {
            appearance::danger(item)
        } else {
            slot_face(item, false)
        };
        aa::rounded(dc, face, modal_shell::px(h, 5), fill, border);
        let inner = modal_shell::aa::inset(face, modal_shell::px(h, 3).max(2));
        let _ = draw_icon(dc, inner, HudIcon::Close, fg, fill);
        Ok(())
    });
}
