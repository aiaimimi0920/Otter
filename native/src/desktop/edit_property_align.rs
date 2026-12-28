//! Split horizontal/vertical alignment buttons and menus for Text and Callout secondary bars.
use super::*;
use crate::text_annotation::{TextAlignH, TextAlignV};
use neuro_mini_ui::{Icon, MenuItem, PropertyField as Field, PropertyKind as Kind};

pub(in crate::desktop) const H_CHOICES: [(TextAlignH, &str); 3] = [
    (TextAlignH::Left, "edit-align-left"),
    (TextAlignH::Center, "edit-align-center"),
    (TextAlignH::Right, "edit-align-right"),
];

pub(in crate::desktop) const V_CHOICES: [(TextAlignV, &str); 3] = [
    (TextAlignV::Top, "edit-align-top"),
    (TextAlignV::Middle, "edit-align-middle"),
    (TextAlignV::Bottom, "edit-align-bottom"),
];

pub(in crate::desktop) fn menu_icon_h(align: TextAlignH) -> Icon {
    match align {
        TextAlignH::Left => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 6h16M4 12h10M4 18h14"/></svg>"#,
        ),
        TextAlignH::Center => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 6h16M7 12h10M5 18h14"/></svg>"#,
        ),
        TextAlignH::Right => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 6h16M10 12h10M6 18h14"/></svg>"#,
        ),
    }
}

pub(super) fn button_icon_h(align: TextAlignH, expanded: bool) -> Icon {
    match (align, expanded) {
        (TextAlignH::Left, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M3.5 5.5h15M3.5 11.2h9.5M3.5 16.9h13"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignH::Left, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M3.5 5.5h15M3.5 11.2h9.5M3.5 16.9h13"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignH::Center, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M3.5 5.5h15M6.2 11.2h9.6M4.5 16.9h13"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignH::Center, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M3.5 5.5h15M6.2 11.2h9.6M4.5 16.9h13"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignH::Right, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M3.5 5.5h15M9 11.2h9.5M5.5 16.9h13"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignH::Right, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M3.5 5.5h15M9 11.2h9.5M5.5 16.9h13"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
    }
}

pub(in crate::desktop) fn menu_icon_v(align: TextAlignV) -> Icon {
    match align {
        TextAlignV::Top => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 4.5h16M12 8.5v11M8.2 12.2 12 8.5l3.8 3.7"/></svg>"#,
        ),
        TextAlignV::Middle => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 12h16M12 3.8v5.2M9.2 6.2 12 9l2.8-2.8M12 20.2V15M9.2 17.8 12 15l2.8 2.8"/></svg>"#,
        ),
        TextAlignV::Bottom => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 19.5h16M12 4.5v11M8.2 11.8 12 15.5l3.8-3.7"/></svg>"#,
        ),
    }
}

pub(super) fn button_icon_v(align: TextAlignV, expanded: bool) -> Icon {
    match (align, expanded) {
        (TextAlignV::Top, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 4.2h15M11 8v10.5M7.5 11.5 11 8l3.5 3.5"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignV::Top, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 4.2h15M11 8v10.5M7.5 11.5 11 8l3.5 3.5"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignV::Middle, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 11.2h15M11 3.5v4.8M8.3 5.7 11 8.3l2.7-2.6M11 19v-4.8M8.3 16.8 11 14.2l2.7 2.6"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignV::Middle, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 11.2h15M11 3.5v4.8M8.3 5.7 11 8.3l2.7-2.6M11 19v-4.8M8.3 16.8 11 14.2l2.7 2.6"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignV::Bottom, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 18.5h15M11 4v10.5M7.5 11 11 14.5 14.5 11"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (TextAlignV::Bottom, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 18.5h15M11 4v10.5M7.5 11 11 14.5 14.5 11"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
    }
}

pub(super) fn field_h(align: TextAlignH, panel: HWND) -> Field {
    Field {
        id: TEXT_ALIGN_H,
        label: crate::ui_text::text("edit-align-horizontal"),
        icon: Some(button_icon_h(
            align,
            split::is_expanded(panel, TEXT_ALIGN_H),
        )),
        kind: Kind::Action {
            value: String::new(),
            active: align != TextAlignH::Left,
            width: 28,
        },
    }
}

pub(super) fn field_v(align: TextAlignV, panel: HWND) -> Field {
    Field {
        id: TEXT_ALIGN_V,
        label: crate::ui_text::text("edit-align-vertical"),
        icon: Some(button_icon_v(
            align,
            split::is_expanded(panel, TEXT_ALIGN_V),
        )),
        kind: Kind::Action {
            value: String::new(),
            active: align != TextAlignV::Top,
            width: 28,
        },
    }
}

pub(super) fn decode_h(raw: &str) -> Option<TextAlignH> {
    H_CHOICES.get(raw.parse::<usize>().ok()?).map(|&(a, _)| a)
}

pub(super) fn decode_v(raw: &str) -> Option<TextAlignV> {
    V_CHOICES.get(raw.parse::<usize>().ok()?).map(|&(a, _)| a)
}

pub(super) unsafe fn execute_menu(
    owner: HWND,
    state: &State,
    id: u16,
    target: &MenuTarget,
) -> Result<()> {
    let panel = state.tool_panel.get();
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, id) else {
        return Ok(());
    };
    let entries: Vec<MenuItem> = {
        let c = state.canvas.borrow();
        let Some(v) = fields::view(&c) else {
            return Ok(());
        };
        if v.tool != crate::editor::Tool::Text {
            return Ok(());
        }
        let text = v
            .selected
            .and_then(|i| c.editor.elements()[i].text.as_ref());
        if id == TEXT_ALIGN_H {
            let cur = text.map_or(c.tool_profiles.text_align_h, |t| t.align_h());
            H_CHOICES
                .iter()
                .enumerate()
                .map(|(i, &(a, key))| MenuItem {
                    id: i as u16 + 1,
                    label: crate::ui_text::text(key).to_owned(),
                    shortcut: String::new(),
                    icon: menu_icon_h(a),
                    selected: a == cur,
                    enabled: true,
                })
                .collect()
        } else {
            let cur = text.map_or(c.tool_profiles.text_align_v, |t| t.align_v());
            V_CHOICES
                .iter()
                .enumerate()
                .map(|(i, &(a, key))| MenuItem {
                    id: i as u16 + 1,
                    label: crate::ui_text::text(key).to_owned(),
                    shortcut: String::new(),
                    icon: menu_icon_v(a),
                    selected: a == cur,
                    enabled: true,
                })
                .collect()
        }
    };
    let selected = {
        let Some(_guard) = super::super::file_dialog::Guard::begin(&state.file_dialog) else {
            return Ok(());
        };
        let menu_owner = neuro_mini_ui::property_window(panel).unwrap_or(panel);
        crate::desktop::strip_theme::track_menu(menu_owner, anchor, entries, false)?
    };
    let Some(idx) = selected.map(|v| v as usize - 1) else {
        return Ok(());
    };
    if !menus::valid_target(owner, state, target) {
        return Ok(());
    }
    apply::value(&mut state.canvas.borrow_mut(), id, Some(&idx.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alignment_split_and_menu_icons_validate_uniquely() {
        let mut seen = Vec::new();
        for a in TextAlignH::ALL {
            let m = menu_icon_h(a);
            m.validate().unwrap();
            assert!(!seen.contains(&m));
            seen.push(m);
            for exp in [false, true] {
                let b = button_icon_h(a, exp);
                b.validate().unwrap();
                assert!(!seen.contains(&b));
                seen.push(b);
            }
        }
        for a in TextAlignV::ALL {
            let m = menu_icon_v(a);
            m.validate().unwrap();
            assert!(!seen.contains(&m));
            seen.push(m);
            for exp in [false, true] {
                let b = button_icon_v(a, exp);
                b.validate().unwrap();
                assert!(!seen.contains(&b));
                seen.push(b);
            }
        }
    }
}
