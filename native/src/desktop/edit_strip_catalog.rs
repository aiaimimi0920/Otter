//! Baseline primary-toolbar groups/icons; Otter retains business commands, while theme libraries consume only generic icons/buttons.
use neuro_mini_ui::{Button, Item};
pub(in crate::desktop) const SETTINGS: u16 = 0x6100;
pub(in crate::desktop) const MODE: u16 = 0x6101;
pub(in crate::desktop) const SHAPE: u16 = 0x6102;
pub(in crate::desktop) const LINE: u16 = 0x6103;
pub(in crate::desktop) const BRUSH: u16 = 0x6104;
pub(in crate::desktop) const LABEL: u16 = 0x6105;
pub(in crate::desktop) const EFFECT: u16 = 0x6106;
pub(super) const OCR: u16 = 0x6108;
pub(super) const TRANSLATE: u16 = 0x6109;
pub(super) const AUTO_REDACT: u16 = crate::desktop::tool_commands::AUTO_REDACT_SENSITIVE as u16;
pub(in crate::desktop) const CROP: u16 = crate::desktop::crop_input::START as u16;
pub(super) const RULER: u16 = crate::desktop::pixel_ruler_hud::TOGGLE as u16;
pub(super) use super::icons::icon;
fn button(id: u16, label: &'static str, command: usize, dropdown: bool) -> Item {
    Item::Button(Button {
        id,
        label: crate::ui_text::text(label),
        icon: icon(command),
        dropdown,
    })
}
pub(in crate::desktop) fn items() -> Vec<Item> {
    let mut items = vec![
        button(SETTINGS, "edit-pin-settings", 0, false),
        button(MODE, "edit-select", 0x53, false),
        button(RULER, "pin-ruler-toggle", RULER as usize, false),
        Item::Divider,
        button(0x1007, "common-undo", 0x1007, false),
        button(0x1008, "common-redo", 0x1008, false),
        Item::Divider,
        button(OCR, "edit-ocr-result", OCR as usize, false),
        button(
            TRANSLATE,
            "edit-translation-result",
            TRANSLATE as usize,
            false,
        ),
        button(
            AUTO_REDACT,
            "tool-auto-redact-sensitive",
            AUTO_REDACT as usize,
            false,
        ),
        Item::Divider,
        button(SHAPE, "edit-rectangle", 0x52, true),
        button(LINE, "edit-line", 0x4c, true),
        button(BRUSH, "edit-pencil", 0x42, true),
        button(LABEL, "edit-text", 0x58, true),
        Item::Divider,
        button(EFFECT, "edit-mosaic", 0x4d, true),
        button(0x57, "edit-eraser", 0x57, true),
        button(CROP, "edit-crop", CROP as usize, true),
    ];
    // A static Divider would keep its 8 DIP even after all slots disappear.
    // The first visible extension carries the separator in its own leading inset.
    let first = crate::desktop::edit_extension_toolbar::FIRST;
    items.extend((first..first + 8).map(Item::Slot));
    items
}
pub(in crate::desktop) fn choices(id: u16) -> &'static [usize] {
    match id {
        SHAPE => &[0x52, 0x45, 0x54, 0x50],
        LINE => &[0x4c, 0x4b],
        BRUSH => &[0x42, 0x4a],
        LABEL => &[0x58, crate::desktop::tool_commands::CALLOUT, 0x4e],
        EFFECT => &[
            0x4d,
            crate::desktop::tool_commands::SOLID_REDACT,
            0x47,
            0x21f1,
            0x21f4,
            crate::desktop::tool_commands::SIMPLIFY,
        ],
        0x57 => &[0x57, crate::desktop::tool_commands::MAGIC_ERASER],
        CROP => &[
            crate::desktop::crop_input::START,
            crate::desktop::crop_input::STRIP_CUT,
            crate::desktop::crop_input::STRIP_INSERT,
        ],
        _ => &[],
    }
}
