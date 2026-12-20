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
        self.valid(global)
    }

    fn valid(self, global: bool) -> bool {
        let Self { key, modifiers } = self;
        // Only US virtual letters, digits and F1..F11. Never admit Windows-key
        // bindings, F12 (debugger), shell navigation, IME or modal keys.
        if modifiers & !(CTRL | ALT | SHIFT) != 0
            || !(key.is_ascii_uppercase() || key.is_ascii_digit() || (0x70..=0x7a).contains(&key))
            || (key == 0x73 && modifiers & ALT != 0)
        {
            return false;
        }
        if global {
            return modifiers & (CTRL | ALT) != 0 || (0x70..=0x7a).contains(&key);
        }
        // Fixed editing commands, clipboard, colors and style shortcuts remain
        // outside the tool namespace even when the corresponding tool is unbound.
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
        if (0x70..=0x7a).contains(&self.key) {
            s.push_str(&format!("F{}", self.key - 0x6f));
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
        // A pre-existing custom global binding wins over the new implicit default.
        // Two explicit bindings for the same shortcut still fail validation.
        if action == "capture.freeze" {
            let chord = Chord {
                key: b'1',
                modifiers: CTRL | SHIFT,
            };
            return (!self
                .bindings
                .iter()
                .any(|b| b.chord == Some(chord) && GLOBAL.iter().any(|(id, _)| *id == b.action)))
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
        // If another explicit binding already owns the implicit capture.freeze chord, leave freeze explicit;
        // otherwise prune entries that exactly match an untouched default.
        let default_policy = Policy::default();
        self.bindings
            .retain(|b| b.action == "capture.freeze" || default_policy.chord(&b.action) != b.chord);
    }

    /// Return the first other action in the same domain already using `chord`.
    pub fn conflict_for(&self, action: &str, chord: Chord) -> Option<&'static str> {
        let domain = if GLOBAL.iter().any(|(id, _)| *id == action) {
            GLOBAL
        } else if CANVAS.iter().any(|(id, _)| *id == action) {
            CANVAS
        } else {
            return None;
        };
        domain
            .iter()
            .find(|(id, _)| *id != action && self.chord(id) == Some(chord))
            .map(|(id, _)| *id)
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if self.bindings.len() > GLOBAL.len() + CANVAS.len() {
            return Err("shortcut_binding_limit");
        }
        for (index, b) in self.bindings.iter().enumerate() {
            let global = GLOBAL.iter().any(|(id, _)| *id == b.action);
            let known_canvas =
                b.action == "tool.spotlight" || CANVAS.iter().any(|(id, _)| *id == b.action);
            if !global && !known_canvas {
                return Err("shortcut_unknown_action");
            }
            if b.chord.is_some_and(|chord| !chord.valid(global)) {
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
        for domain in [GLOBAL, CANVAS] {
            for (i, (id, _)) in domain.iter().enumerate() {
                if let Some(chord) = self.chord(id) {
                    if domain[..i]
                        .iter()
                        .any(|(prior, _)| self.chord(prior) == Some(chord))
                    {
                        return Err("shortcut_conflict");
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn binding(id: &str, key: u8, modifiers: u8) -> Binding {
        Binding {
            action: id.into(),
            chord: Some(Chord { key, modifiers }),
        }
    }
    #[test]
    fn freeze_default_preserves_an_existing_override_and_respects_unbind() {
        let mut policy = Policy::default();
        let key = binding("capture.freeze", b'1', CTRL | SHIFT);
        assert_eq!(policy.chord("capture.freeze"), key.chord);
        policy
            .bindings
            .push(binding("capture.live", b'1', CTRL | SHIFT));
        policy.validate().unwrap();
        assert_eq!(policy.chord("capture.freeze"), None);
        policy.bindings.push(key);
        assert_eq!(policy.validate(), Err("shortcut_conflict"));
        policy.bindings[1].chord = None;
        policy.bindings.remove(0);
        policy.validate().unwrap();
        assert_eq!(policy.chord("capture.freeze"), None);
    }
    #[test]
    fn defaults_unbound_swap_and_collision() {
        let mut p = Policy::default();
        assert!(p.validate().is_ok());
        assert_eq!(
            p.chord("pin.restore-input"),
            Some(Chord {
                key: b'4',
                modifiers: CTRL | ALT
            })
        );
        assert_eq!(
            p.fullscreen,
            Fullscreen {
                enabled: false,
                scope: Scope::GamesOnly
            }
        );
        p.bindings.push(binding("capture.region", b'2', CTRL));
        assert_eq!(p.validate(), Err("shortcut_conflict"));
        p.bindings.push(binding("capture.live", b'1', CTRL));
        assert!(p.validate().is_ok());
        p.bindings[0].chord = None;
        assert_eq!(p.chord("capture.region"), None);
        assert!(p.validate().is_ok());
    }
    #[test]
    fn invalid_wire_and_reserved_keys_fail_closed() {
        assert!(serde_json::from_str::<Binding>(r#"{"action":"capture.region"}"#).is_err());
        for (id, key, mods) in [
            ("capture.live", b'A', 0),
            ("capture.live", 0x73, ALT),
            ("capture.live", b'A', 8),
            ("tool.blur", b'S', CTRL),
            ("tool.blur", b'C', 0),
            ("tool.unknown", b'A', 0),
        ] {
            let p = Policy {
                bindings: vec![binding(id, key, mods)],
                ..Default::default()
            };
            assert!(p.validate().is_err());
        }
    }
    #[test]
    fn silent_ocr_and_quick_save_defaults_custom_conflicts_and_legacy_json() {
        let mut p = Policy::default();
        assert_eq!(p.chord("capture.ocr"), None);
        assert_eq!(p.chord("capture.quick-save"), None);
        assert!(p.validate().is_ok());

        p.bindings.push(binding("capture.ocr", b'T', CTRL | ALT));
        p.bindings
            .push(binding("capture.quick-save", b'S', CTRL | ALT));
        assert!(p.validate().is_ok());
        assert_eq!(
            p.chord("capture.ocr"),
            Some(Chord {
                key: b'T',
                modifiers: CTRL | ALT,
            })
        );
        assert_eq!(
            p.chord("capture.quick-save"),
            Some(Chord {
                key: b'S',
                modifiers: CTRL | ALT,
            })
        );

        let mut conflict_primary = Policy::default();
        conflict_primary
            .bindings
            .push(binding("capture.ocr", b'1', CTRL));
        assert_eq!(conflict_primary.validate(), Err("shortcut_conflict"));

        let mut conflict_pair = Policy::default();
        conflict_pair
            .bindings
            .push(binding("capture.ocr", b'9', CTRL | SHIFT));
        conflict_pair
            .bindings
            .push(binding("capture.quick-save", b'9', CTRL | SHIFT));
        assert_eq!(conflict_pair.validate(), Err("shortcut_conflict"));

        let legacy_json = r#"{"bindings":[{"action":"capture.region","chord":{"key":49,"modifiers":2}}],"fullscreen":{"enabled":false,"scope":"games_only"}}"#;
        let legacy: Policy = serde_json::from_str(legacy_json).unwrap();
        assert!(legacy.validate().is_ok());
        assert_eq!(legacy.chord("capture.ocr"), None);
        assert_eq!(legacy.chord("capture.quick-save"), None);
    }

    #[test]
    fn spotlight_variants_bind_independently_and_accept_legacy_alias() {
        let mut p = Policy::default();
        assert_eq!(canvas_command("tool.spot.rect"), Some(0x21f1));
        assert_eq!(canvas_command("tool.spot.round"), Some(0x21f2));
        assert_eq!(canvas_command("tool.spot.ellipse"), Some(0x21f3));
        assert_eq!(canvas_command("tool.spotlight"), Some(0x21f1));
        p.set_chord(
            "tool.spot.rect",
            Some(Chord {
                key: b'1',
                modifiers: 0,
            }),
        );
        p.set_chord(
            "tool.spot.round",
            Some(Chord {
                key: b'2',
                modifiers: 0,
            }),
        );
        p.set_chord(
            "tool.spot.ellipse",
            Some(Chord {
                key: b'3',
                modifiers: 0,
            }),
        );
        assert!(p.validate().is_ok());

        let legacy = Policy {
            bindings: vec![binding("tool.spotlight", b'8', 0)],
            ..Default::default()
        };
        assert!(legacy.validate().is_ok());
        assert_eq!(
            legacy.chord("tool.spot.rect"),
            Some(Chord {
                key: b'8',
                modifiers: 0
            })
        );
    }
}
