//! Four personal preset slots reuse the strip's target identity, modal gates and property edits.
use super::*;
use crate::ui_text::text;
use neuro_mini_ui::{Icon, MenuItem, PropertyField, PropertyKind};
use otter_core::tool_style_presets::{StylePresetSlot, SLOT_COUNT};
use windows::{
    core::{w, HSTRING},
    Win32::UI::Input::KeyboardAndMouse::*,
};

#[path = "edit_property_preset_buttons.rs"]
mod buttons;
use super::preset_selection::Plan;
use super::{preset_capture as capture, preset_values as values};

pub(in crate::desktop) const FIRST: u16 = 47;
pub(in crate::desktop) const MENU: isize = 31701;
pub(in crate::desktop) const OVERWRITE: isize = 31702;
const LABELS: [&str; SLOT_COUNT] = [
    "preset-slot-1",
    "preset-slot-2",
    "preset-slot-3",
    "preset-slot-4",
];

pub(super) fn index(id: u16) -> Option<usize> {
    id.checked_sub(FIRST)
        .map(usize::from)
        .filter(|&i| i < SLOT_COUNT)
}
pub(super) fn append(
    state: &State,
    c: &Canvas,
    fields: &mut Vec<PropertyField>,
) -> Option<[buttons::Preview; SLOT_COUNT]> {
    let (tool, _, family) = capture::target(c)?;
    let current = capture::current(c, tool, family);
    let saved = state.appearance.presets();
    Some(std::array::from_fn(|i| {
        let slot = saved.slot(family, i);
        let preview = buttons::Preview::from(slot);
        fields.push(PropertyField {
            id: FIRST + i as u16,
            label: text(LABELS[i]),
            icon: Some(preview.icon()),
            kind: PropertyKind::Action {
                value: String::new(),
                active: current == slot && capture::selection_matches(c, family, slot),
                width: 28,
            },
        });
        preview
    }))
}
pub(super) unsafe fn sync(panel: HWND, previews: Option<[buttons::Preview; SLOT_COUNT]>) {
    if let Some(previews) = previews {
        buttons::sync(panel, previews);
    }
}

pub(in crate::desktop) unsafe fn gesture(
    owner: HWND,
    state: &State,
    child: HWND,
    gesture: isize,
) -> Result<()> {
    let panel = state.tool_panel.get();
    let Some(id) = buttons::slot_id(panel, child) else {
        return Ok(());
    };
    let target = {
        let c = state.canvas.borrow();
        if !IsWindowVisible(panel).as_bool() || !ready(state, &c) {
            return Ok(());
        }
        MenuTarget::capture(&c)
    };
    let reset = if gesture == MENU {
        let choice = super::super::tool_panel::popup::preserve(state, || menu(state, panel, id))?;
        if !menus::valid_target(owner, state, &target) {
            return Ok(());
        }
        match choice {
            Some(1) => false,
            Some(2) => true,
            _ => return Ok(()),
        }
    } else {
        false
    };
    let i = index(id).expect("preset slot");
    let (slot, family) = {
        let c = state.canvas.borrow();
        let Some((tool, _, family)) = capture::target(&c) else {
            return Ok(());
        };
        (capture::current(&c, tool, family), family)
    };
    if let Err(error) = state.appearance.save_preset(|doc| {
        if reset {
            doc.reset_style_preset(family, i)
        } else {
            doc.write_style_preset(i, slot)
        }
    }) {
        eprintln!("native-style-preset-save: {error}");
        super::super::modal_message::show(
            Some(owner),
            &HSTRING::from(text("preset-slot-save-failed")),
            w!("Otter"),
            MB_OK | MB_ICONWARNING,
        );
    }
    Ok(())
}

unsafe fn menu(state: &State, panel: HWND, id: u16) -> Result<Option<u16>> {
    let Some(anchor) = neuro_mini_ui::property_anchor(panel, id) else {
        return Ok(None);
    };
    let Some(_guard) = super::super::file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(None);
    };
    let _popup = state.modals.enter_popup(&state.file_dialog);
    let entries = ["preset-slot-save", "preset-slot-reset"]
        .into_iter()
        .enumerate()
        .map(|(i, key)| MenuItem {
            id: i as u16 + 1,
            label: text(key).into(),
            shortcut: String::new(),
            icon: Icon::stroke(""),
            selected: false,
            enabled: state.appearance.available(),
        })
        .collect();
    crate::desktop::strip_theme::track_menu(panel, anchor, entries, true)
}

pub(super) unsafe fn apply(owner: HWND, state: &State, i: usize) -> Result<()> {
    let mut c = state.canvas.borrow_mut();
    let Some((tool, bubble, family)) = capture::target(&c) else {
        return Ok(());
    };
    let slot = state.appearance.presets().slot(family, i);
    match super::preset_selection::prepare(&c, tool, slot)? {
        Plan::Immediate => {
            c.preset_blur = None;
            super::preset_selection::apply(&mut c, slot, None)?;
            values::update_profile(&mut c, tool, bubble, slot);
            if matches!(slot, StylePresetSlot::Redact(_))
                && c.tool == crate::editor::Tool::Blur
                && c.blur_ready.is_none()
            {
                drop(c);
                super::super::blur_input::start(owner, state);
            }
        }
        Plan::Prepare(request, pending) => {
            c.preset_blur = Some(pending);
            drop(c);
            super::super::blur_input::queue(owner, state, request);
        }
    }
    Ok(())
}

// Plain Alt+4 belongs to pin OCR even while the property strip is visible.
fn shortcut(key: usize, shift: bool) -> Option<usize> {
    let i = key.checked_sub(b'1' as usize)?;
    (i < SLOT_COUNT && shift == (i == 3)).then_some(i)
}

pub(in crate::desktop) unsafe fn key(owner: HWND, state: &State, m: &MSG) -> bool {
    if m.message != WM_SYSKEYDOWN {
        return false;
    }
    let Some(i) = shortcut(m.wParam.0, GetKeyState(VK_SHIFT.0 as i32) < 0) else {
        return false;
    };
    if GetKeyState(VK_MENU.0 as i32) >= 0
        || [VK_CONTROL, VK_LWIN, VK_RWIN]
            .iter()
            .any(|k| GetKeyState(k.0 as i32) < 0)
        || state.modals.blocked()
        || state.inline_text.borrow().is_some()
        || !state.lifetime.owns(owner)
    {
        return false;
    }
    let panel = state.tool_panel.get();
    if !IsWindowVisible(panel).as_bool() {
        return false;
    }
    let field = FIRST + i as u16;
    let focus = GetFocus();
    if (m.hwnd != owner || focus != owner) && !buttons::slot_focused(panel, m.hwnd, focus) {
        return false;
    }
    let enabled = {
        let c = state.canvas.borrow();
        ready(state, &c)
            && capture::target(&c).is_some()
            && neuro_mini_ui::property_anchor(panel, field).is_some()
    };
    if !enabled {
        return false;
    }
    if m.lParam.0 & (1 << 30) == 0 {
        if let Err(error) = apply(owner, state, i).and_then(|_| super::finish(owner, state, field))
        {
            eprintln!("native-style-preset-apply: {error}");
        }
    }
    true
}

#[test]
fn fourth_preset_leaves_alt_four_to_pin_ocr() {
    for (k, shift, expected) in [
        (b'1', false, Some(0)),
        (b'2', false, Some(1)),
        (b'3', false, Some(2)),
        (b'4', false, None),
        (b'4', true, Some(3)),
        (b'5', true, None),
        (b'1', true, None),
    ] {
        assert_eq!(
            shortcut(usize::from(k), shift),
            expected,
            "{k}, shift={shift}"
        );
    }
    assert!(text(LABELS[3]).contains("Alt+Shift+4"));
}
