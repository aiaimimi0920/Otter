//! Allowlisted keycap labels; ordinary typing never leaves classification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutChord {
    pub keys: Vec<&'static str>,
}

pub struct SafeShortcut;

impl SafeShortcut {
    /// Classify a Windows virtual-key into a non-sensitive shortcut chord.
    /// Returns `None` at entry for bare modifiers and ordinary typing keys.
    pub fn classify(vk: u16, mods: Modifiers) -> Option<ShortcutChord> {
        if matches!(vk, 0x10..=0x12 | 0x14 | 0x5B..=0x5C | 0x90..=0x91 | 0xA0..=0xA5) {
            return None;
        }
        let main = nav_or_function_label(vk).or_else(|| {
            (mods.ctrl || mods.alt || mods.win)
                .then(|| chord_main_label(vk))
                .flatten()
        })?;
        let mut keys = Vec::with_capacity(5);
        for (on, name) in [
            (mods.ctrl, "Ctrl"),
            (mods.alt, "Alt"),
            (mods.shift, "Shift"),
            (mods.win, "Win"),
        ] {
            if on {
                keys.push(name);
            }
        }
        keys.push(main);
        Some(ShortcutChord { keys })
    }
}

fn nav_or_function_label(vk: u16) -> Option<&'static str> {
    const FKEYS: [&str; 24] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14",
        "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
    ];
    if (0x70..=0x87).contains(&vk) {
        return Some(FKEYS[usize::from(vk - 0x70)]);
    }
    match vk {
        0x09 => Some("Tab"),
        0x0D => Some("Enter"),
        0x13 => Some("Pause"),
        0x1B => Some("Esc"),
        0x21 => Some("PgUp"),
        0x22 => Some("PgDn"),
        0x23 => Some("End"),
        0x24 => Some("Home"),
        0x25 => Some("Left"),
        0x26 => Some("Up"),
        0x27 => Some("Right"),
        0x28 => Some("Down"),
        0x2C => Some("PrtSc"),
        0x2D => Some("Ins"),
        0x2E => Some("Del"),
        _ => None,
    }
}

fn chord_main_label(vk: u16) -> Option<&'static str> {
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    if (0x41..=0x5A).contains(&vk) {
        return Some(LETTERS[usize::from(vk - 0x41)]);
    }
    if (0x30..=0x39).contains(&vk) {
        return Some(DIGITS[usize::from(vk - 0x30)]);
    }
    match vk {
        0x08 => Some("Bksp"),
        0x20 => Some("Space"),
        0xBA => Some(";"),
        0xBB => Some("+"),
        0xBC => Some(","),
        0xBD => Some("-"),
        0xBE => Some("."),
        0xBF => Some("/"),
        0xC0 => Some("`"),
        0xDB => Some("["),
        0xDC => Some("\\"),
        0xDD => Some("]"),
        0xDE => Some("'"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_ordinary_key_ranges_are_rejected_without_command_modifiers() {
        let keys = (b'A' as u16..=b'Z' as u16)
            .chain(0x30..=0x39)
            .chain(0x60..=0x6f)
            .chain(0xba..=0xc0)
            .chain(0xdb..=0xe2)
            .chain([0x08, 0x20, 0x14]);
        for vk in keys {
            for shift in [false, true] {
                assert!(
                    SafeShortcut::classify(
                        vk,
                        Modifiers {
                            shift,
                            ..Modifiers::default()
                        }
                    )
                    .is_none(),
                    "vk={vk:#04x}"
                );
            }
        }
    }
}
