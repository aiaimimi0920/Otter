//! Graphite owner-draw for the search frame, native catalog rows and action buttons.
use super::*;
use crate::desktop::{chrome_skin, modal_shell::aa};
use neuro_mini_ui::theme::{Face, Feedback, Interaction};
#[path = "art_picker_icons.rs"]
mod icons;
use icons::Glyph;

unsafe fn rounded(dc: HDC, rc: RECT, radius: i32, fill: u32, edge: u32, focus: Option<(u32, u32)>) {
    if let Some((signal, contrast)) = focus {
        aa::rounded(dc, rc, radius, signal, contrast);
        aa::rounded(dc, aa::inset(rc, 1), radius - 1, fill, signal);
    } else {
        aa::rounded(dc, rc, radius, fill, edge);
    }
}

pub(super) unsafe fn root(h: HWND, dc: HDC, ui: &Ui<'_>) -> Result<()> {
    let t = strip_theme::current();
    let c = t.colors();
    let p = |n| px(h, n);
    let mut bounds = RECT::default();
    GetClientRect(h, &mut bounds)?;
    aa::fill(dc, bounds, c.background);
    aa::rounded(dc, bounds, p(8), c.background, c.edge);
    let divider = RECT {
        left: 1,
        top: p(44),
        right: bounds.right - 1,
        bottom: p(44) + 1,
    };
    aa::fill(dc, divider, c.line);

    let field = search_box(h, bounds.right);
    let focus = GetFocus();
    let active = !focus.is_invalid()
        && GetParent(focus).ok() == Some(h)
        && matches!(GetDlgCtrlID(focus), SEARCH | CLEAR);
    let style = t.style(Face::Field { invalid: false }, Interaction::Idle, active);
    rounded(dc, field, p(6), style.fill, style.edge, style.focus);
    Glyph::Search.draw(dc, p(24), p(22), p(16), if active { c.text } else { c.dim });

    let status = GetDlgItem(Some(h), STATUS)?;
    if GetWindowLongW(status, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0 {
        let frame = ui.frame.borrow();
        let (glyph, color) = if frame.loading {
            (Glyph::Loading, Feedback::Info.ink(t))
        } else if frame.failure.is_some() {
            (Glyph::Failed, Feedback::Danger.ink(t))
        } else if frame.catalog.is_none() {
            (Glyph::Node, c.muted)
        } else {
            (Glyph::Empty, c.muted)
        };
        glyph.draw(dc, bounds.right / 2, p(74), p(24), color);
    }
    Ok(())
}

pub(super) unsafe fn draw(item: &DRAWITEMSTRUCT, ui: &Ui<'_>) {
    let dc = item.hDC;
    let save = SaveDC(dc);
    if save == 0 {
        return;
    }
    let font = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    if font.0 != 0 {
        SelectObject(dc, HGDIOBJ(font.0 as _));
    }
    SetBkMode(dc, TRANSPARENT);
    if item.CtlID == LIST as u32 {
        row(item, ui);
    } else {
        button(item);
    }
    let _ = RestoreDC(dc, save);
}

unsafe fn label(dc: HDC, value: &str, mut rc: RECT, ink: u32, centered: bool) {
    if value.is_empty() || rc.left >= rc.right {
        return;
    }
    SetTextColor(dc, bgr(ink));
    DrawTextW(
        dc,
        &mut value.encode_utf16().collect::<Vec<_>>(),
        &mut rc,
        DT_VCENTER
            | DT_SINGLELINE
            | DT_NOPREFIX
            | DT_END_ELLIPSIS
            | if centered { DT_CENTER } else { DT_LEFT },
    );
}

unsafe fn button(item: &DRAWITEMSTRUCT) {
    let t = strip_theme::current();
    let c = t.colors();
    let (dc, h, rc) = (item.hDC, item.hwndItem, item.rcItem);
    let id = item.CtlID as i32;
    let hot = item.itemState.0 & ODS_HOTLIGHT.0 != 0
        || !GetPropW(h, w!("NeuroMini.Button.Hover")).is_invalid();
    let state = chrome_skin::interaction(
        item.itemState.0 & ODS_DISABLED.0 == 0,
        hot,
        item.itemState.0 & ODS_SELECTED.0 != 0,
    );
    let focused = item.itemState.0 & ODS_FOCUS.0 != 0 || GetFocus() == h;
    let action = matches!(id, REFRESH | SETTINGS);
    let face = if action { Face::Secondary } else { Face::Close };
    let mut style = t.style(face, state, focused);
    let back = if id == CLEAR { c.field } else { c.background };
    aa::fill(dc, rc, back);
    if !action && state == Interaction::Idle {
        style.fill = back;
        style.edge = back;
        style.ink = c.muted;
    } else if id == IDCANCEL.0 && matches!(state, Interaction::Hover | Interaction::Pressed) {
        style.ink = Feedback::Danger.ink(t);
        style.fill = aa::mix(back, Feedback::Danger.mark(), 14, 100);
        style.edge = style.fill;
    }
    rounded(dc, rc, px(h, 5), style.fill, style.edge, style.focus);
    if action {
        label(dc, &text(h), rc, style.ink, true);
    } else {
        let icon = if id == CLEAR {
            Glyph::Clear
        } else {
            Glyph::Close
        };
        icon.draw(
            dc,
            (rc.left + rc.right) / 2,
            (rc.top + rc.bottom) / 2,
            px(h, 16),
            style.ink,
        );
    }
}

unsafe fn row(item: &DRAWITEMSTRUCT, ui: &Ui<'_>) {
    let t = strip_theme::current();
    let c = t.colors();
    let (dc, rc) = (item.hDC, item.rcItem);
    aa::fill(dc, rc, c.background);
    if item.itemID == u32::MAX {
        return;
    }
    let displayed = ui.frame.borrow().displayed();
    let Some(art) = displayed
        .as_ref()
        .and_then(|catalog| catalog.handshake.capability(item.itemData))
    else {
        return;
    };
    let p = |n| px(item.hwndItem, n);
    let why = reason(ui, item.itemData, art.enabled);
    let allowed = why.is_empty();
    let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
    let focused = selected && GetFocus() == item.hwndItem;
    let hot = allowed && ui.hovered.get() == Some(item.itemID as usize);
    let (fill, ink) = if !allowed {
        (if selected { c.control } else { c.background }, c.dim)
    } else if selected {
        (
            aa::mix(c.background, c.accent, if hot { 17 } else { 11 }, 100),
            c.accent,
        )
    } else {
        (if hot { c.hot } else { c.background }, c.text)
    };
    if selected || hot {
        let focus = t.style(Face::Secondary, Interaction::Idle, focused).focus;
        rounded(dc, rc, p(5), fill, fill, focus);
    }
    let cy = (rc.top + rc.bottom) / 2;
    if selected {
        let mark = RECT {
            left: rc.left + p(2),
            top: rc.top + p(7),
            right: rc.left + p(5),
            bottom: rc.bottom - p(7),
        };
        aa::rounded(dc, mark, p(2), ink, ink);
    }
    Glyph::Node.draw(
        dc,
        rc.left + p(17),
        cy,
        p(17),
        if selected || !allowed { ink } else { c.muted },
    );
    let mut body = RECT {
        left: rc.left + p(34),
        right: rc.right - p(9),
        ..rc
    };
    if !allowed {
        // Keep the reason readable alongside long catalog labels. The full localized text
        // is also present in LBS_HASSTRINGS for native accessibility and type-ahead.
        let reason = why.trim_start_matches([' ', '·']);
        let mut extent = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &reason.encode_utf16().collect::<Vec<_>>(), &mut extent);
        let width = extent.cx.min(((body.right - body.left) * 2 / 3).max(0));
        body.right -= width + p(24);
        Glyph::Blocked.draw(dc, body.right + p(11), cy, p(14), ink);
        label(
            dc,
            reason,
            RECT {
                left: body.right + p(22),
                right: rc.right - p(7),
                ..rc
            },
            ink,
            false,
        );
    } else if selected {
        Glyph::Return.draw(dc, body.right - p(8), cy, p(16), ink);
        body.right -= p(22);
    }
    if ui.id_rows.get() {
        body.bottom = cy;
        label(
            dc,
            art.id,
            RECT {
                left: body.left,
                top: cy,
                right: body.right,
                ..rc
            },
            c.dim,
            false,
        );
    }
    label(dc, art.label, body, ink, false);
}
