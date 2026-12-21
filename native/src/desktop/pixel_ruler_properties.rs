//! Redesigned ruler secondary bar: direct [Line][Angle] buttons, split [Visibility] cycle+menu button, and [Single] toggle.
use super::*;
use otter_core::pixel_rulers::{Kind, Visibility};
#[path = "pixel_ruler_icons.rs"]
mod icons;

const TYPES: [&str; 2] = ["pin-ruler-line", "pin-ruler-angle"];
const VIEWS: [&str; 3] = [
    "pin-ruler-always",
    "pin-ruler-measuring",
    "pin-ruler-export",
];

fn visibility_index(visibility: Visibility) -> usize {
    match visibility {
        Visibility::Always => 0,
        Visibility::Measuring => 1,
        Visibility::Export => 2,
    }
}

pub(super) fn fields_for(c: &Canvas, panel: HWND) -> Vec<neuro_mini_ui::PropertyField> {
    let list = &c.ruler.list;
    let vis = visibility_index(list.visibility);
    vec![
        neuro_mini_ui::PropertyField {
            id: RULER_LINE,
            label: crate::ui_text::text(TYPES[0]),
            icon: Some(icons::button(0)),
            kind: neuro_mini_ui::PropertyKind::Action {
                value: String::new(),
                active: list.kind == Kind::Line,
                width: 28,
            },
        },
        neuro_mini_ui::PropertyField {
            id: RULER_ANGLE,
            label: crate::ui_text::text(TYPES[1]),
            icon: Some(icons::button(1)),
            kind: neuro_mini_ui::PropertyKind::Action {
                value: String::new(),
                active: list.kind == Kind::Angle,
                width: 28,
            },
        },
        neuro_mini_ui::PropertyField {
            id: RULER_VISIBILITY,
            label: crate::ui_text::text(VIEWS[vis]),
            icon: Some(icons::split_visibility_button(
                vis,
                split::is_expanded(panel, RULER_VISIBILITY),
            )),
            kind: neuro_mini_ui::PropertyKind::Action {
                value: String::new(),
                active: false,
                width: 28,
            },
        },
        neuro_mini_ui::PropertyField {
            id: RULER_SINGLE,
            label: crate::ui_text::text("pin-ruler-single"),
            icon: Some(icons::button(5)),
            kind: neuro_mini_ui::PropertyKind::Action {
                value: String::new(),
                active: list.single,
                width: 28,
            },
        },
    ]
}

#[cfg(test)]
pub(super) fn fields(c: &Canvas) -> Vec<neuro_mini_ui::PropertyField> {
    fields_for(c, HWND::default())
}

pub(super) fn choose(c: &mut Canvas, id: u16, selected: usize) {
    c.ruler.list.cancel();
    match id {
        RULER_LINE => {
            c.ruler.list.kind = if selected == 1 {
                Kind::Angle
            } else {
                Kind::Line
            };
        }
        RULER_ANGLE => {
            c.ruler.list.kind = Kind::Angle;
        }
        RULER_SINGLE => {
            c.ruler.list.single = !c.ruler.list.single;
        }
        _ => {
            c.ruler.list.set_visibility(match selected {
                0 => Visibility::Always,
                2 => Visibility::Export,
                _ => Visibility::Measuring,
            });
        }
    }
}

pub(super) unsafe fn execute(
    owner: HWND,
    state: &State,
    id: u16,
    target: &MenuTarget,
    open_menu: bool,
) -> Result<()> {
    if matches!(id, RULER_LINE | RULER_ANGLE | RULER_SINGLE) {
        if state.canvas.borrow().ruler.enabled && menus::valid_target(owner, state, target) {
            let sel = usize::from(id == RULER_ANGLE);
            choose(&mut state.canvas.borrow_mut(), id, sel);
            persist(state)?;
        }
        return Ok(());
    }
    if id == RULER_VISIBILITY && !open_menu {
        if state.canvas.borrow().ruler.enabled && menus::valid_target(owner, state, target) {
            let mut c = state.canvas.borrow_mut();
            let next = (visibility_index(c.ruler.list.visibility) + 1) % VIEWS.len();
            choose(&mut c, RULER_VISIBILITY, next);
            drop(c);
            persist(state)?;
        }
        return Ok(());
    }
    let panel = state.tool_panel.get();
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, id) else {
        return Ok(());
    };
    let current = {
        let c = state.canvas.borrow();
        if !c.ruler.enabled {
            return Ok(());
        }
        visibility_index(c.ruler.list.visibility)
    };
    let entries = visibility_entries(current)?;
    let selected = {
        let Some(_guard) = super::super::file_dialog::Guard::begin(&state.file_dialog) else {
            return Ok(());
        };
        let _popup = state.modals.enter_popup(&state.file_dialog);
        neuro_mini_ui::set_property_expanded(panel, id, true)?;
        let active = windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow();
        let menu_owner = if neuro_mini_ui::owner(panel) == Some(owner)
            && (active == panel || neuro_mini_ui::property_window(panel) == Some(active))
        {
            active
        } else {
            owner
        };
        let result = crate::native_menu::cascade::track_compact(
            menu_owner,
            entries,
            POINT {
                x: anchor.left,
                y: anchor.bottom,
            },
        );
        if neuro_mini_ui::is_toolbar(panel) {
            neuro_mini_ui::set_property_expanded(panel, id, false)?;
        }
        result?
    };
    if let Some(selected) = selected.filter(|i| *i > 0 && *i <= VIEWS.len()) {
        if menus::valid_target(owner, state, target) && state.canvas.borrow().ruler.enabled {
            choose(
                &mut state.canvas.borrow_mut(),
                RULER_VISIBILITY,
                selected - 1,
            );
            persist(state)?;
        }
    }
    Ok(())
}

fn persist(state: &State) -> Result<()> {
    state
        .ruler_options
        .set(state.canvas.borrow().ruler.list.options());
    state.ruler_update_requested.set(true);
    unsafe { PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0)) }
}

pub(in crate::desktop) fn visibility_entries(
    current: usize,
) -> Result<Vec<crate::native_menu::Item>> {
    let mut items = Vec::with_capacity(VIEWS.len());
    for (i, key) in VIEWS.iter().enumerate() {
        items.push(crate::native_menu::Item {
            delete: None,
            preview: None,
            thumbnail: Some(icons::thumbnail(2 + i)?),
            accent: None,
            command: i + 1,
            label: format!(
                "{}{}",
                crate::ui_text::text(key),
                if i == current { "\t✓" } else { "" }
            ),
            enabled: true,
            checked: i == current,
            radio: true,
            default: false,
            separator: false,
            children: None,
        });
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ruler_menu_labels_and_checked_icons_match_both_language_contracts() {
        use crate::display_language::DisplayLanguage;
        let before = crate::ui_text::current_language();
        let canvas = Canvas::new(None).unwrap();
        for (language, types, views) in [
            (
                DisplayLanguage::SimplifiedChinese,
                ["线段标尺", "角度标尺"],
                ["总是显示", "退出后消失", "允许导出"],
            ),
            (
                DisplayLanguage::English,
                ["Line segment ruler", "Angle ruler"],
                ["Always visible", "Hide outside ruler mode", "Allow export"],
            ),
        ] {
            crate::ui_text::set_language(language);
            let buttons = fields(&canvas);
            assert_eq!([buttons[0].label, buttons[1].label], types);
            for current in 0..views.len() {
                let rows = visibility_entries(current).unwrap();
                assert_eq!(rows.len(), views.len());
                for (i, row) in rows.iter().enumerate() {
                    assert_eq!(row.label.split('\t').next().unwrap(), views[i]);
                    assert_eq!(row.checked, i == current);
                    assert_eq!(row.label.ends_with("\t✓"), i == current);
                    assert!(row
                        .thumbnail
                        .as_ref()
                        .unwrap()
                        .pixels()
                        .chunks_exact(4)
                        .any(|p| p[3] > 0));
                }
            }
        }
        crate::ui_text::set_language(before);
    }
    #[test]
    fn ruler_direct_modes_and_visibility_split_preserve_document_and_other_pin() {
        let mut c = Canvas::new(None).unwrap();
        let other = Canvas::new(None).unwrap();
        c.ruler.enabled = true;
        let stamp = c.editor.document_stamp();
        let f = fields(&c);
        assert_eq!(
            f.iter().map(|item| item.id).collect::<Vec<_>>(),
            [RULER_LINE, RULER_ANGLE, RULER_VISIBILITY, RULER_SINGLE]
        );
        for (selected, visibility) in [
            Visibility::Always,
            Visibility::Measuring,
            Visibility::Export,
        ]
        .into_iter()
        .enumerate()
        {
            choose(&mut c, RULER_VISIBILITY, selected);
            assert_eq!(c.ruler.list.visibility, visibility);
            choose(&mut c, RULER_ANGLE, 0);
            assert_eq!(c.ruler.list.kind, Kind::Angle);
            assert_eq!(c.ruler.list.visibility, visibility);
            choose(&mut c, RULER_LINE, 0);
            assert_eq!(c.ruler.list.kind, Kind::Line);
            assert_eq!(c.ruler.list.visibility, visibility);
        }
        assert!(stamp.matches(&c.editor));
        assert_eq!(other.ruler.list.visibility, Visibility::Measuring);
    }
    #[test]
    fn ruler_glyphs_validate_distinct_clean_and_split_icons() {
        let mut seen = Vec::new();
        for idx in 0..6 {
            let icon = icons::button(idx);
            icon.validate().unwrap();
            assert!(!seen.contains(&icon));
            seen.push(icon);
        }
        for vis in 0..3 {
            for exp in [false, true] {
                let icon = icons::split_visibility_button(vis, exp);
                icon.validate().unwrap();
                assert!(!seen.contains(&icon));
                seen.push(icon);
            }
        }
    }
}
