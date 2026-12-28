//! Secondary property bar adapter for `OverlayStrip`: reuses Pin (`钉图`)'s exact
//! `edit_properties::fields::fields_for`, `edit_properties::apply`, `color_dialog`, `installed_fonts`,
//! `edit_properties::badge`, `edit_properties::align`, `edit_properties::split`, and `property_panel_captions`!
use super::OverlayStrip;
use crate::{
    desktop::{
        color_dialog::{self, Options as ColorOptions},
        edit_properties::{
            align, apply, badge, fields, font_picker, split, DASH, FILL, FONT, LEADER_COLOR,
            ONLY_MARKS, RATIO, REVIEW_MARK, SHAPE, SOLID_COLOR, SPOT_BLUR, STROKE, TEXT_ALIGN_H,
            TEXT_ALIGN_V,
        },
        installed_fonts,
        overlay_board::{BoardOutcome, OverlayBoard, OverlaySpecial},
        popup_menu::target::MenuTarget,
        property_panel_captions,
    },
    stroke_style::{Color, DashPattern},
};
use neuro_mini_ui::{ColorAction, Icon, MenuItem, Rgba};
use std::cell::{Cell, RefCell};
use windows::{
    core::Result,
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{
            SetWindowDisplayAffinity, SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            WDA_EXCLUDEFROMCAPTURE,
        },
    },
};

pub(super) unsafe fn refresh_properties(strip: &OverlayStrip, context: u64, board: &OverlayBoard) {
    let panel = strip.panel;
    if !neuro_mini_ui::ready(panel) {
        return;
    }
    let mut list = if board.special != OverlaySpecial::None {
        Vec::new()
    } else {
        fields::fields_for(&board.canvas, panel)
    };
    // On transparent/live overlays, omit static-bitmap controls (Eraser marks-only and Spotlight background blur).
    list.retain(|f| f.id != ONLY_MARKS && f.id != SPOT_BLUR);

    let captions = property_panel_captions::Captions::new(list.iter());
    if neuro_mini_ui::set_properties(panel, context, list, true).is_ok() {
        split::sync_buttons(panel, &[REVIEW_MARK, TEXT_ALIGN_H, TEXT_ALIGN_V]);
        if let Some(prop_hwnd) = neuro_mini_ui::property_window(panel) {
            let _ = SetWindowDisplayAffinity(prop_hwnd, WDA_EXCLUDEFROMCAPTURE);
            let _ = SetWindowPos(
                prop_hwnd,
                Some(strip.band()),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            if let Some(owner) = neuro_mini_ui::owner(panel) {
                let _ = captions.sync(prop_hwnd, owner, || true);
            }
        }
    }
}

/// Execute a secondary property bar control action.
/// Holds NO `RefCell<OverlayBoard>` borrow across modal popup message pumps (`track_menu` / `track_list` / `color_dialog::track`).
pub(super) unsafe fn execute_property(
    strip: &OverlayStrip,
    board: &RefCell<OverlayBoard>,
    id: u16,
    current: &impl Fn() -> bool,
) -> Result<BoardOutcome> {
    let panel = strip.panel;
    let Some(edit) = neuro_mini_ui::take_property_edit(panel, id) else {
        return Ok(BoardOutcome::Idle);
    };
    let menu_req = split::take_menu_request(panel, id);
    let Some(root) = neuro_mini_ui::property_window(panel) else {
        return Ok(BoardOutcome::Idle);
    };
    let target = {
        let b = board.borrow();
        if edit.context != strip.prop_context.get()
            || b.special != OverlaySpecial::None
            || matches!(id, ONLY_MARKS | SPOT_BLUR)
            || !fields::fields_for(&b.canvas, panel)
                .iter()
                .any(|f| f.id == id)
        {
            return Ok(BoardOutcome::Idle);
        }
        MenuTarget::capture(&b.canvas)
    };
    let valid = || {
        current()
            && strip.prop_context.get() == edit.context
            && neuro_mini_ui::property_window(panel) == Some(root)
            && board
                .try_borrow()
                .is_ok_and(|b| b.special == OverlaySpecial::None && target.matches(&b.canvas))
    };
    let popup_guard = &strip.popup_open;
    if id == REVIEW_MARK && menu_req {
        let _exp = split::ExpandedGuard::enter(panel, REVIEW_MARK);
        track_badge_menu(panel, board, popup_guard, &valid)?;
        return Ok(BoardOutcome::Repaint);
    }
    if matches!(id, TEXT_ALIGN_H | TEXT_ALIGN_V) && menu_req {
        let _exp = split::ExpandedGuard::enter(panel, id);
        track_align_menu(panel, board, id, popup_guard, &valid)?;
        return Ok(BoardOutcome::Repaint);
    }
    if matches!(id, STROKE | FILL | SOLID_COLOR | LEADER_COLOR) {
        track_color_popup(panel, board, id, popup_guard, &valid)?;
        return Ok(BoardOutcome::Repaint);
    }
    if id == FONT {
        track_font_popup(panel, board, popup_guard, &valid)?;
        return Ok(BoardOutcome::Repaint);
    }
    if matches!(id, DASH | SHAPE) {
        track_dash_or_shape_menu(panel, board, id, popup_guard, &valid)?;
        return Ok(BoardOutcome::Repaint);
    }
    let mut b = board.borrow_mut();
    apply::value(&mut b.canvas, id, edit.value.as_deref())?;
    if id == RATIO {
        if let Some(active) = edit.active {
            b.canvas.tool_profiles.shapes.lock_aspect = active;
        }
    }
    Ok(BoardOutcome::Repaint)
}

unsafe fn track_color_popup(
    panel: HWND,
    board: &RefCell<OverlayBoard>,
    id: u16,
    popup_guard: &Cell<bool>,
    valid: &impl Fn() -> bool,
) -> Result<()> {
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, id) else {
        return Ok(());
    };
    let options = {
        let b = board.borrow();
        let Some(v) = fields::view(&b.canvas) else {
            return Ok(());
        };
        let initial = if id == SOLID_COLOR {
            let Color(r, g, bl) = v.style.solid_mask().unwrap_or(v.style.color());
            Rgba::rgb(r, g, bl)
        } else if id == LEADER_COLOR {
            let (Color(r, g, bl), a) = v
                .selected
                .and_then(|i| b.canvas.editor.elements()[i].text.as_ref())
                .and_then(|t| t.leader_color())
                .unwrap_or((
                    b.canvas.tool_profiles.callout_style.leader_color,
                    b.canvas.tool_profiles.callout_style.leader_alpha,
                ));
            Rgba {
                r,
                g,
                b: bl,
                a: (a * 255.0).round() as u8,
            }
        } else if id == FILL {
            let Color(r, g, bl) = v.style.fill().unwrap_or(v.style.color());
            let a = if v.style.fill().is_some() {
                v.style.paint_alpha().fill()
            } else {
                0.0
            };
            Rgba {
                r,
                g,
                b: bl,
                a: (a * 255.0).round() as u8,
            }
        } else {
            let Color(r, g, bl) = v.style.color();
            Rgba {
                r,
                g,
                b: bl,
                a: (v.style.paint_alpha().stroke() * 255.0).round() as u8,
            }
        };
        ColorOptions {
            initial,
            palette: b
                .palette
                .colors
                .iter()
                .copied()
                .filter(|p| id != SOLID_COLOR || p.a == 255)
                .collect(),
            allow_alpha: id != SOLID_COLOR,
            screen_pick: false,
        }
    };
    let owner = neuro_mini_ui::property_window(panel).unwrap_or(panel);
    popup_guard.set(true);
    let res = color_dialog::track(owner, anchor, options);
    popup_guard.set(false);
    if !valid() {
        return Ok(());
    }
    let res = res?;
    let mut b = board.borrow_mut();
    if id != SOLID_COLOR {
        b.palette.colors = res.palette;
    }
    if let ColorAction::Apply(c) = res.action {
        if id == SOLID_COLOR {
            if let Some(v) = fields::view(&b.canvas) {
                apply::restyle(
                    &mut b.canvas,
                    v.selected,
                    v.style.with_solid_mask(Some(Color(c.r, c.g, c.b))),
                );
            }
        } else if id == LEADER_COLOR {
            apply::leader_rgba(&mut b.canvas, c)?;
        } else {
            apply::rgba(&mut b.canvas, id == FILL, c);
        }
        b.palette.active = c;
    }
    Ok(())
}

unsafe fn track_font_popup(
    panel: HWND,
    board: &RefCell<OverlayBoard>,
    popup_guard: &Cell<bool>,
    valid: &impl Fn() -> bool,
) -> Result<()> {
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, FONT) else {
        return Ok(());
    };
    let Some(cur) = font_picker::current(&board.borrow().canvas) else {
        return Ok(());
    };
    let fonts = installed_fonts::list()?;
    let sel = fonts.iter().position(|n| *n == cur);
    popup_guard.set(true);
    let _ = neuro_mini_ui::set_property_expanded(panel, FONT, true);
    let picked = crate::desktop::strip_theme::track_list(panel, anchor, fonts.to_vec(), sel);
    let _ = neuro_mini_ui::set_property_expanded(panel, FONT, false);
    popup_guard.set(false);
    if !valid() {
        return Ok(());
    }
    if let Some(font) = picked?.and_then(|idx| fonts.get(idx)) {
        apply::font(&mut board.borrow_mut().canvas, font, None)?;
    }
    Ok(())
}

unsafe fn track_badge_menu(
    panel: HWND,
    board: &RefCell<OverlayBoard>,
    popup_guard: &Cell<bool>,
    valid: &impl Fn() -> bool,
) -> Result<()> {
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, REVIEW_MARK) else {
        return Ok(());
    };
    let cur = board.borrow().canvas.tool_profiles.review_mark;
    let entries: Vec<MenuItem> = badge::CHOICES
        .iter()
        .enumerate()
        .map(|(i, &(m, key))| MenuItem {
            id: i as u16 + 1,
            label: crate::ui_text::text(key).to_owned(),
            shortcut: String::new(),
            icon: badge::menu_icon(m),
            selected: m == cur,
            enabled: true,
        })
        .collect();
    let owner = neuro_mini_ui::property_window(panel).unwrap_or(panel);
    popup_guard.set(true);
    let picked = crate::desktop::strip_theme::track_menu(owner, anchor, entries, false);
    popup_guard.set(false);
    if !valid() {
        return Ok(());
    }
    if let Some(idx) = picked?.map(|v| v as usize - 1) {
        apply::value(
            &mut board.borrow_mut().canvas,
            REVIEW_MARK,
            Some(&idx.to_string()),
        )?;
    }
    Ok(())
}

unsafe fn track_align_menu(
    panel: HWND,
    board: &RefCell<OverlayBoard>,
    id: u16,
    popup_guard: &Cell<bool>,
    valid: &impl Fn() -> bool,
) -> Result<()> {
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, id) else {
        return Ok(());
    };
    let entries: Vec<MenuItem> = {
        let b = board.borrow();
        let Some(v) = fields::view(&b.canvas) else {
            return Ok(());
        };
        let text = v
            .selected
            .and_then(|i| b.canvas.editor.elements()[i].text.as_ref());
        if id == TEXT_ALIGN_H {
            let cur = text.map_or(b.canvas.tool_profiles.text_align_h, |t| t.align_h());
            align::H_CHOICES
                .iter()
                .enumerate()
                .map(|(i, &(a, key))| MenuItem {
                    id: i as u16 + 1,
                    label: crate::ui_text::text(key).to_owned(),
                    shortcut: String::new(),
                    icon: align::menu_icon_h(a),
                    selected: a == cur,
                    enabled: true,
                })
                .collect()
        } else {
            let cur = text.map_or(b.canvas.tool_profiles.text_align_v, |t| t.align_v());
            align::V_CHOICES
                .iter()
                .enumerate()
                .map(|(i, &(a, key))| MenuItem {
                    id: i as u16 + 1,
                    label: crate::ui_text::text(key).to_owned(),
                    shortcut: String::new(),
                    icon: align::menu_icon_v(a),
                    selected: a == cur,
                    enabled: true,
                })
                .collect()
        }
    };
    let owner = neuro_mini_ui::property_window(panel).unwrap_or(panel);
    popup_guard.set(true);
    let picked = crate::desktop::strip_theme::track_menu(owner, anchor, entries, false);
    popup_guard.set(false);
    if !valid() {
        return Ok(());
    }
    if let Some(idx) = picked?.map(|v| v as usize - 1) {
        apply::value(&mut board.borrow_mut().canvas, id, Some(&idx.to_string()))?;
    }
    Ok(())
}

unsafe fn track_dash_or_shape_menu(
    panel: HWND,
    board: &RefCell<OverlayBoard>,
    id: u16,
    popup_guard: &Cell<bool>,
    valid: &impl Fn() -> bool,
) -> Result<()> {
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, id) else {
        return Ok(());
    };
    let (items, cur, compact): (Vec<(String, Icon)>, usize, bool) = {
        let b = board.borrow();
        let Some(v) = fields::view(&b.canvas) else {
            return Ok(());
        };
        if id == SHAPE {
            let cur = match v.tool {
                crate::editor::Tool::SpotRounded => 1,
                crate::editor::Tool::SpotEllipse => 2,
                _ => 0,
            };
            (
                ["tool-shape-rect", "tool-shape-round", "tool-shape-ellipse"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, k)| (crate::ui_text::text(k).to_owned(), fields::shape_icon(i)))
                    .collect(),
                cur,
                false,
            )
        } else {
            let cur = match v.style.dash() {
                DashPattern::Solid => 0,
                DashPattern::Dash => 1,
                _ => 2,
            };
            (
                ["edit-solid-line", "edit-dashed-line", "edit-dotted-line"]
                    .map(|k| (crate::ui_text::text(k).to_owned(), Icon::stroke("")))
                    .into(),
                cur,
                true,
            )
        }
    };
    let entries = items
        .into_iter()
        .enumerate()
        .map(|(i, (label, icon))| MenuItem {
            id: i as u16 + 1,
            label,
            shortcut: String::new(),
            icon,
            selected: i == cur,
            enabled: true,
        })
        .collect();
    popup_guard.set(true);
    let _ = neuro_mini_ui::set_property_expanded(panel, id, true);
    let picked = crate::desktop::strip_theme::track_menu(panel, anchor, entries, compact);
    let _ = neuro_mini_ui::set_property_expanded(panel, id, false);
    popup_guard.set(false);
    if !valid() {
        return Ok(());
    }
    if let Some(idx) = picked?.map(|v| v as usize - 1) {
        apply::value(&mut board.borrow_mut().canvas, id, Some(&idx.to_string()))?;
    }
    Ok(())
}
