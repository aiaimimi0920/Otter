//! Compact ruler controls; current-pin options also become the persisted defaults for new pins.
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
pub(super) fn fields(c: &Canvas) -> Vec<neuro_mini_ui::PropertyField> {
    let list = &c.ruler.list;
    let mut fields: Vec<_> = [
        (
            RULER_KIND,
            TYPES[usize::from(list.kind == Kind::Angle)],
            usize::from(list.kind == Kind::Angle),
        ),
        (
            RULER_VISIBILITY,
            VIEWS[match list.visibility {
                Visibility::Always => 0,
                Visibility::Measuring => 1,
                Visibility::Export => 2,
            }],
            2 + match list.visibility {
                Visibility::Always => 0,
                Visibility::Measuring => 1,
                Visibility::Export => 2,
            },
        ),
    ]
    .into_iter()
    .map(|(id, label, index)| neuro_mini_ui::PropertyField {
        id,
        label: crate::ui_text::text(label),
        icon: Some(icons::button(index)),
        kind: neuro_mini_ui::PropertyKind::Action {
            value: String::new(),
            active: false,
            width: 28,
        },
    })
    .collect();
    fields.push(neuro_mini_ui::PropertyField {
        id: RULER_SINGLE,
        label: crate::ui_text::text("pin-ruler-single"),
        icon: Some(icons::button(5)),
        kind: neuro_mini_ui::PropertyKind::Action {
            value: String::new(),
            active: list.single,
            width: 28,
        },
    });
    fields
}
// Like the existing shape selector, this is a compact menu trigger, not an
// immediate action. The picture/check glyph denotes inclusion, never download.
pub(super) fn choose(c: &mut Canvas, id: u16, selected: usize) {
    c.ruler.list.cancel();
    if id == RULER_KIND {
        c.ruler.list.kind = if selected == 1 {
            Kind::Angle
        } else {
            Kind::Line
        };
    } else if id == RULER_SINGLE {
        c.ruler.list.single = !c.ruler.list.single;
    } else {
        c.ruler.list.visibility = match selected {
            0 => Visibility::Always,
            2 => Visibility::Export,
            _ => Visibility::Measuring,
        };
    }
    c.ruler.list.changed();
}
pub(super) unsafe fn execute(
    owner: HWND,
    state: &State,
    id: u16,
    target: &MenuTarget,
) -> Result<()> {
    if id == RULER_SINGLE {
        if state.canvas.borrow().ruler.enabled && menus::valid_target(owner, state, target) {
            choose(&mut state.canvas.borrow_mut(), id, 0);
            persist(state)?;
        }
        return Ok(());
    }
    let panel = state.tool_panel.get();
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, id) else {
        return Ok(());
    };
    let (keys, current) = {
        let c = state.canvas.borrow();
        if !c.ruler.enabled {
            return Ok(());
        }
        if id == RULER_KIND {
            (
                TYPES.to_vec(),
                usize::from(c.ruler.list.kind == Kind::Angle),
            )
        } else {
            (
                VIEWS.to_vec(),
                match c.ruler.list.visibility {
                    Visibility::Always => 0,
                    Visibility::Measuring => 1,
                    Visibility::Export => 2,
                },
            )
        }
    };
    let entries = entries(id, current)?;
    let selected = {
        let Some(_guard) = super::super::file_dialog::Guard::begin(&state.file_dialog) else {
            return Ok(());
        };
        neuro_mini_ui::set_property_expanded(panel, id, true)?;
        // A real BUTTON press activates the floating property root, not its pin.
        // Use only this pin's currently attached UI as the modal owner; never
        // activate/focus anything here. track_compact still requires this exact
        // root to be foreground and continuously checks foreground/capture.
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
    if let Some(selected) = selected.filter(|i| *i > 0 && *i <= keys.len()) {
        if menus::valid_target(owner, state, target) && state.canvas.borrow().ruler.enabled {
            choose(&mut state.canvas.borrow_mut(), id, selected - 1);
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
pub(in crate::desktop) fn entries(
    id: u16,
    current: usize,
) -> Result<Vec<crate::native_menu::Item>> {
    let (keys, offset) = if id == RULER_KIND {
        (TYPES.as_slice(), 0)
    } else {
        (VIEWS.as_slice(), 2)
    };
    keys.iter()
        .enumerate()
        .map(|(i, key)| {
            Ok(crate::native_menu::Item {
                delete: None,
                preview: None,
                thumbnail: Some(icons::thumbnail(offset + i)?),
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
            })
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ruler_menu_labels_and_checked_icons_match_both_language_contracts() {
        use crate::display_language::DisplayLanguage;
        let before = crate::ui_text::current_language();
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
            for (id, labels) in [
                (RULER_KIND, types.as_slice()),
                (RULER_VISIBILITY, views.as_slice()),
            ] {
                for current in 0..labels.len() {
                    for (i, row) in entries(id, current).unwrap().iter().enumerate() {
                        assert_eq!(row.label.split('\t').next().unwrap(), labels[i]);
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
        }
        crate::ui_text::set_language(before);
    }
    #[test]
    fn ruler_dropdowns_share_visibility_without_touching_editor_or_other_pin() {
        let mut c = Canvas::new(None).unwrap();
        let other = Canvas::new(None).unwrap();
        c.ruler.enabled = true;
        let stamp = c.editor.document_stamp();
        let fields = fields(&c);
        assert_eq!(
            fields.iter().map(|f| f.id).collect::<Vec<_>>(),
            [RULER_KIND, RULER_VISIBILITY, RULER_SINGLE]
        );
        assert!(fields
            .iter()
            .all(|f| matches!(&f.kind, neuro_mini_ui::PropertyKind::Action { value, width: 28, active: false } if value.is_empty())));
        for selected in 0..3 {
            choose(&mut c, RULER_VISIBILITY, selected);
            let visibility = c.ruler.list.visibility;
            choose(&mut c, RULER_KIND, 1);
            assert_eq!(c.ruler.list.kind, Kind::Angle);
            assert_eq!(c.ruler.list.visibility, visibility);
            choose(&mut c, RULER_KIND, 0);
            assert_eq!(c.ruler.list.visibility, visibility);
        }
        assert!(stamp.matches(&c.editor));
        assert_eq!(other.ruler.list.visibility, Visibility::Measuring);
    }
    #[test]
    fn ruler_icon_selectors_project_each_option_with_current_tooltip() {
        let mut c = Canvas::new(None).unwrap();
        let mut icons = Vec::new();
        for (id, keys, field) in [
            (RULER_KIND, TYPES.as_slice(), 0),
            (RULER_VISIBILITY, VIEWS.as_slice(), 1),
        ] {
            for (index, key) in keys.iter().enumerate() {
                choose(&mut c, id, index);
                let fields = fields(&c);
                assert_eq!(fields[field].label, crate::ui_text::text(key));
                let icon = fields[field].icon.clone().unwrap();
                icon.validate().unwrap();
                assert!(
                    !icons.contains(&icon),
                    "each option must have a distinct glyph"
                );
                icons.push(icon);
            }
        }
        assert_eq!(icons.len(), 5);
    }
}
