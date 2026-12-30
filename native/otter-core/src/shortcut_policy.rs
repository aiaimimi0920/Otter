//! Built-in keyboard policy. Command identities are independent of the keys assigned to them.
use serde::Serialize;

pub const MAX_REVISION: u64 = (1 << 53) - 1;
pub const ALT: u8 = 1;
pub const CTRL: u8 = 2;
pub const SHIFT: u8 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    GamesOnly,
    AllFullscreen,
}
crate::impl_json_enum! {
    for Scope { "games_only" => GamesOnly, "all_fullscreen" => AllFullscreen }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Fullscreen {
    pub enabled: bool,
    pub scope: Scope,
}
crate::impl_json_object! {
    for Fullscreen (deny_unknown) {
        req "enabled" => enabled: bool,
        req "scope" => scope: Scope,
    }
}

impl Default for Fullscreen {
    fn default() -> Self {
        Self {
            enabled: false,
            scope: Scope::GamesOnly,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Chord {
    pub key: u8,
    pub modifiers: u8,
}
crate::impl_json_object! {
    for Chord (deny_unknown) {
        req "key" => key: u8,
        req "modifiers" => modifiers: u8,
    }
}

impl Chord {
    pub fn is_valid(self, global: bool) -> bool {
        // Keep historical profiles readable, but never offer new bindings
        // shadowed by the fixed OCR and print commands.
        self.valid(global) && (global || !matches!(self.key, b'4' | b'P') || self.modifiers != CTRL)
    }

    fn valid(self, global: bool) -> bool {
        let Self { key, modifiers } = self;
        let extended = global && matches!(key, 0x2c | 0x7c..=0x87);
        // Never admit Windows-key bindings, F12 (debugger), shell navigation, IME or modal keys.
        let allowed_key = extended
            || key.is_ascii_uppercase()
            || key.is_ascii_digit()
            || (0x70..=0x7a).contains(&key)
            || (global && key == 0xc0);
        if modifiers & !(CTRL | ALT | SHIFT) != 0
            || !allowed_key
            || (key == 0x73 && modifiers & ALT != 0)
        {
            return false;
        }
        if global {
            return extended || modifiers & (CTRL | ALT) != 0 || (0x70..=0x7a).contains(&key);
        }
        // Fixed editing commands, clipboard, colors and style shortcuts remain
        // outside the tool/pin namespace even when the corresponding action is unbound.
        if modifiers & CTRL != 0
            && matches!(
                key,
                b'A' | b'C' | b'D' | b'E' | b'H' | b'O' | b'S' | b'V' | b'X' | b'Y' | b'Z'
            )
        {
            return false;
        }
        modifiers & ALT == 0
            && key != 0x73
            && (modifiers & CTRL != 0 || !matches!(key, b'C' | b'D' | b'F' | b'O' | b'Q'))
            && !(modifiers == SHIFT && key == b'1')
    }

    pub fn label(self) -> String {
        let mut s = String::new();
        for (bit, label) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
            if self.modifiers & bit != 0 {
                s.push_str(label);
            }
        }
        if self.key == 0x2c {
            s.push_str("PrintScreen");
        } else if matches!(self.key, 0x70..=0x7a | 0x7c..=0x87) {
            s.push_str(&format!("F{}", self.key - 0x6f));
        } else if self.key == 0xc0 {
            s.push('`');
        } else {
            s.push(char::from(self.key));
        }
        s
    }
}

pub const GLOBAL: &[(&str, u8)] = &[
    ("capture.region", b'1'),
    ("capture.live", b'2'),
    ("capture.scroll", b'3'),
    ("capture.delay", 0),
    ("pin.restore-input", b'4'),
    ("shortcuts.toggle", 0),
    ("capture.record", 0),
    ("canvas.whiteboard", 0),
    ("capture.ocr", 0),
    ("capture.quick-save", 0),
    ("capture.freeze", b'1'),
    ("group.switch-next", 0xc0),
    ("group.show-all", 0),
    ("capture.quick-access", 0),
    ("capture.tutorial", 0),
    ("capture.screen", 0),
    ("capture.window", 0),
    ("capture.last", 0),
];
pub const PIN: &[(&str, u8)] = &[
    ("pin.group-new", b'G'),
    ("pin.export-vault", 0),
    ("pin.copy-mcp", 0),
];
pub const CANVAS: &[(&str, u8)] = &[
    ("tool.pan", b'V'),
    ("tool.select", b'S'),
    ("tool.brush", b'B'),
    ("tool.line", b'L'),
    ("tool.bezier", b'K'),
    ("tool.paintbrush", b'J'),
    ("tool.text", b'X'),
    ("tool.serial", b'N'),
    ("tool.mosaic", b'M'),
    ("tool.blur", b'G'),
    ("tool.eraser", b'W'),
    ("tool.rectangle", b'R'),
    ("tool.ellipse", b'E'),
    ("tool.triangle", b'T'),
    ("tool.polygon", b'P'),
    ("tool.spot.rect", 0),
    ("tool.spot.round", 0),
    ("tool.spot.ellipse", 0),
    ("tool.magnifier", 0),
];
pub fn canvas_command(id: &str) -> Option<usize> {
    Some(match id {
        "tool.spotlight" | "tool.spot.rect" => 0x21f1,
        "tool.spot.round" => 0x21f2,
        "tool.spot.ellipse" => 0x21f3,
        "tool.magnifier" => 0x21f4,
        _ => usize::from(
            CANVAS
                .iter()
                .find(|(action, key)| *action == id && *key != 0)?
                .1,
        ),
    })
}

fn is_local_action(action: &str) -> bool {
    CANVAS.iter().any(|(id, _)| *id == action) || PIN.iter().any(|(id, _)| *id == action)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Binding {
    pub action: String,
    // Explicit null means unbound. Omission must not silently unbind a command.
    pub chord: Option<Chord>,
}
crate::impl_json_object! {
    for Binding (deny_unknown) {
        req "action" => action: String,
        req "chord" => chord: Option<Chord>,
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Policy {
    pub bindings: Vec<Binding>,
    pub fullscreen: Fullscreen,
}
crate::impl_json_object! {
    for Policy (deny_unknown) {
        req "bindings" => bindings: Vec<Binding>,
        req "fullscreen" => fullscreen: Fullscreen,
    }
}

impl Policy {
    pub fn chord(&self, action: &str) -> Option<Chord> {
        if let Some(binding) = self.bindings.iter().find(|b| b.action == action) {
            return binding.chord;
        }
        if action == "tool.spot.rect" {
            if let Some(legacy) = self.bindings.iter().find(|b| b.action == "tool.spotlight") {
                return legacy.chord;
            }
        } else if action == "tool.spotlight" {
            if let Some(rect) = self.bindings.iter().find(|b| b.action == "tool.spot.rect") {
                return rect.chord;
            }
        }
        // A pre-existing custom binding wins over implicit defaults.
        if action == "capture.freeze" || action == "group.switch-next" {
            let chord = if action == "capture.freeze" {
                Chord {
                    key: b'1',
                    modifiers: CTRL | SHIFT,
                }
            } else {
                Chord {
                    key: 0xc0,
                    modifiers: CTRL,
                }
            };
            return (!self
                .bindings
                .iter()
                .any(|b| b.chord == Some(chord) && GLOBAL.iter().any(|(id, _)| *id == b.action)))
            .then_some(chord);
        }
        if action == "pin.group-new" {
            let chord = Chord {
                key: b'G',
                modifiers: CTRL,
            };
            return (!self.bindings.iter().any(|b| {
                b.chord == Some(chord)
                    && (is_local_action(&b.action) || b.action == "tool.spotlight")
            }))
            .then_some(chord);
        }
        GLOBAL
            .iter()
            .map(|pair| {
                (
                    pair,
                    if pair.0 == "pin.restore-input" {
                        CTRL | ALT
                    } else {
                        CTRL
                    },
                )
            })
            .chain(CANVAS.iter().map(|pair| (pair, 0)))
            .find(|((id, key), _)| *id == action && *key != 0)
            .map(|((_, key), modifiers)| Chord {
                key: *key,
                modifiers,
            })
    }

    /// Update a single action binding cleanly, dropping redundant default entries and preserving order.
    pub fn set_chord(&mut self, action: &str, chord: Option<Chord>) {
        if action == "tool.spot.rect" {
            self.bindings.retain(|b| b.action != "tool.spotlight");
        }
        if let Some(existing) = self.bindings.iter_mut().find(|b| b.action == action) {
            existing.chord = chord;
        } else {
            self.bindings.push(Binding {
                action: action.into(),
                chord,
            });
        }
        let default_policy = Policy::default();
        self.bindings.retain(|b| {
            b.action == "capture.freeze"
                || b.action == "group.switch-next"
                || b.action == "pin.group-new"
                || default_policy.chord(&b.action) != b.chord
        });
    }

    /// Return the first other action in the same domain already using `chord`.
    pub fn conflict_for(&self, action: &str, chord: Chord) -> Option<&'static str> {
        if GLOBAL.iter().any(|(id, _)| *id == action) {
            return GLOBAL
                .iter()
                .find(|(id, _)| *id != action && self.chord(id) == Some(chord))
                .map(|(id, _)| *id);
        }
        if is_local_action(action) {
            return CANVAS
                .iter()
                .chain(PIN.iter())
                .find(|(id, _)| *id != action && self.chord(id) == Some(chord))
                .map(|(id, _)| *id);
        }
        None
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.bindings.len() > GLOBAL.len() + CANVAS.len() + PIN.len() {
            return Err("shortcut_binding_limit");
        }
        for (index, b) in self.bindings.iter().enumerate() {
            let global = GLOBAL.iter().any(|(id, _)| *id == b.action);
            let known_local = b.action == "tool.spotlight" || is_local_action(&b.action);
            if !global && !known_local {
                return Err("shortcut_unknown_action");
            }
            if b.chord.is_some_and(|chord| {
                if b.action == "pin.copy-mcp" {
                    !chord.is_valid(false)
                } else {
                    !chord.valid(global)
                }
            }) {
                return Err("shortcut_reserved_key");
            }
            if self.bindings[..index].iter().any(|previous| {
                previous.action == b.action
                    || matches!(
                        (previous.action.as_str(), b.action.as_str()),
                        ("tool.spotlight", "tool.spot.rect") | ("tool.spot.rect", "tool.spotlight")
                    )
            }) {
                return Err("shortcut_duplicate_action");
            }
        }
        for (i, (id, _)) in GLOBAL.iter().enumerate() {
            if let Some(chord) = self.chord(id) {
                if GLOBAL[..i]
                    .iter()
                    .any(|(prior, _)| self.chord(prior) == Some(chord))
                {
                    return Err("shortcut_conflict");
                }
            }
        }
        let local: Vec<&str> = CANVAS.iter().chain(PIN.iter()).map(|(id, _)| *id).collect();
        for (i, &id) in local.iter().enumerate() {
            if let Some(chord) = self.chord(id) {
                if local[..i]
                    .iter()
                    .any(|prior| self.chord(prior) == Some(chord))
                {
                    return Err("shortcut_conflict");
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "shortcut_policy_tests.rs"]
mod tests;
