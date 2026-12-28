//! Split badge selector for the serial tool: main-area clicks cycle marks, while the bottom-right corner caret (or a 450 ms hold) opens a compact badge menu.
use super::*;
use crate::editor::stamp::Mark;
use neuro_mini_ui::{Icon, MenuItem, PropertyField as Field, PropertyKind as Kind};

pub(in crate::desktop) const CHOICES: [(Option<Mark>, &str); 5] = [
    (None, "edit-badge-number"),
    (Some(Mark::Pass), "edit-badge-pass"),
    (Some(Mark::Issue), "edit-badge-issue"),
    (Some(Mark::Warning), "edit-badge-warning"),
    (Some(Mark::Question), "edit-badge-question"),
];

pub(super) fn is_expanded(panel: HWND) -> bool {
    split::is_expanded(panel, REVIEW_MARK)
}

#[cfg(test)]
pub(in crate::desktop) fn take_menu_request(panel: HWND) -> bool {
    split::take_menu_request(panel, REVIEW_MARK)
}

pub(super) fn button_icon(mark: Option<Mark>, expanded: bool) -> Icon {
    match (mark, expanded) {
        (None, false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M7.5 6.5 11 3.5V17.5M7.5 17.5H14.5" /><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (None, true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M7.5 6.5 11 3.5V17.5M7.5 17.5H14.5" /><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (Some(Mark::Pass), false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 11 9 15.5 17.5 5.5" /><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (Some(Mark::Pass), true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 11 9 15.5 17.5 5.5" /><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (Some(Mark::Issue), false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M5.5 5.5 15.5 15.5M15.5 5.5 5.5 15.5" /><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (Some(Mark::Issue), true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M5.5 5.5 15.5 15.5M15.5 5.5 5.5 15.5" /><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (Some(Mark::Warning), false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M10.5 3.5V11.5" /><circle cx="10.5" cy="16.5" r="1.5" fill="currentColor" stroke="none" /><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (Some(Mark::Warning), true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round"><path d="M10.5 3.5V11.5" /><circle cx="10.5" cy="16.5" r="1.5" fill="currentColor" stroke="none" /><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (Some(Mark::Question), false) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M6.8 6.8C6.8 4.2 14.2 4.2 14.2 7.5C14.2 10 10.5 10.2 10.5 12.6" /><circle cx="10.5" cy="16.8" r="1.5" fill="currentColor" stroke="none" /><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
        (Some(Mark::Question), true) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M6.8 6.8C6.8 4.2 14.2 4.2 14.2 7.5C14.2 10 10.5 10.2 10.5 12.6" /><circle cx="10.5" cy="16.8" r="1.5" fill="currentColor" stroke="none" /><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none" /></svg>"#,
        ),
    }
}

pub(in crate::desktop) fn menu_icon(mark: Option<Mark>) -> Icon {
    match mark {
        None => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.2" /><path d="M10.2 9.5 12.2 7.8V16.2M10 16.2H14.4" /></svg>"#,
        ),
        Some(Mark::Pass) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.2" /><path d="M8.2 12.2 10.8 14.8 16 9.4" /></svg>"#,
        ),
        Some(Mark::Issue) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><circle cx="12" cy="12" r="9.2" /><path d="M9.2 9.2 14.8 14.8M14.8 9.2 9.2 14.8" /></svg>"#,
        ),
        Some(Mark::Warning) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><circle cx="12" cy="12" r="9.2" /><path d="M12 7.4V12.6" /><circle cx="12" cy="15.8" r="1.1" fill="currentColor" stroke="none" /></svg>"#,
        ),
        Some(Mark::Question) => Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><circle cx="12" cy="12" r="9.2" /><path d="M9.6 9.6C9.6 7.4 14.4 7.4 14.4 9.9C14.4 11.6 12 11.8 12 13.4" /><circle cx="12" cy="16.1" r="1.1" fill="currentColor" stroke="none" /></svg>"#,
        ),
    }
}

pub(super) fn field(mark: Option<Mark>, expanded: bool) -> Field {
    Field {
        id: REVIEW_MARK,
        label: crate::ui_text::text("edit-review-mark"),
        icon: Some(button_icon(mark, expanded)),
        kind: Kind::Action {
            value: String::new(),
            active: mark.is_some(),
            width: 28,
        },
    }
}

pub(super) fn decode_choice(raw: &str) -> Option<Option<Mark>> {
    let idx = raw.parse::<usize>().ok()?;
    CHOICES.get(idx).map(|&(mark, _)| mark)
}

pub(super) unsafe fn execute_menu(owner: HWND, state: &State, target: &MenuTarget) -> Result<()> {
    let panel = state.tool_panel.get();
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, REVIEW_MARK) else {
        return Ok(());
    };
    let current = {
        let c = state.canvas.borrow();
        let Some(v) = fields::view(&c) else {
            return Ok(());
        };
        if v.tool != crate::editor::Tool::Serial || v.selected.is_some() {
            return Ok(());
        }
        c.tool_profiles.review_mark
    };
    let entries: Vec<MenuItem> = CHOICES
        .iter()
        .enumerate()
        .map(|(i, &(mark, key))| MenuItem {
            id: i as u16 + 1,
            label: crate::ui_text::text(key).to_owned(),
            shortcut: String::new(),
            icon: menu_icon(mark),
            selected: mark == current,
            enabled: true,
        })
        .collect();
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
    apply::value(
        &mut state.canvas.borrow_mut(),
        REVIEW_MARK,
        Some(&idx.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn badge_icons_and_hit_zones_cover_all_marks_and_dpi_scales() {
        let mut seen = Vec::new();
        for &(mark, _) in &CHOICES {
            let menu = menu_icon(mark);
            menu.validate().unwrap();
            assert!(!seen.contains(&menu));
            seen.push(menu);
            for expanded in [false, true] {
                let btn = button_icon(mark, expanded);
                btn.validate().unwrap();
                assert!(!seen.contains(&btn));
                seen.push(btn);
            }
        }
        for (idx, &(expected, _)) in CHOICES.iter().enumerate() {
            assert_eq!(decode_choice(&idx.to_string()), Some(expected));
        }
        assert_eq!(decode_choice("5"), None);
        assert!(split::hit_corner(28, 28, 96, 16, 16));
        assert!(!split::hit_corner(28, 28, 96, 15, 16));
        assert!(!split::hit_corner(28, 28, 96, 10, 10));
        assert!(split::hit_corner(56, 56, 192, 32, 32));
        assert!(!split::hit_corner(56, 56, 192, 31, 32));
    }
}
