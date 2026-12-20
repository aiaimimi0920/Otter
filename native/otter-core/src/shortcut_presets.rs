//! Named global shortcut presets for one-click migration from common capture tools.
use crate::shortcut_policy::{Binding, Chord, Fullscreen, Policy, ALT, CTRL, GLOBAL, SHIFT};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Preset {
    Otter,
    Snipaste,
    WeChat,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Otter, Self::Snipaste, Self::WeChat];

    pub fn policy(self, fullscreen: Fullscreen) -> Policy {
        let mut policy = Policy {
            bindings: Vec::new(),
            fullscreen,
        };
        let overrides: &[(&str, Option<Chord>)] = match self {
            Self::Otter => &[],
            Self::Snipaste => &[
                (
                    "capture.region",
                    Some(Chord {
                        key: 0x70,
                        modifiers: 0,
                    }),
                ), // F1
                (
                    "capture.live",
                    Some(Chord {
                        key: 0x71,
                        modifiers: 0,
                    }),
                ), // F2
                (
                    "capture.scroll",
                    Some(Chord {
                        key: 0x72,
                        modifiers: 0,
                    }),
                ), // F3
                (
                    "capture.freeze",
                    Some(Chord {
                        key: 0x70,
                        modifiers: SHIFT,
                    }),
                ), // Shift+F1
                (
                    "capture.ocr",
                    Some(Chord {
                        key: 0x73,
                        modifiers: 0,
                    }),
                ), // F4
            ],
            Self::WeChat => &[
                (
                    "capture.region",
                    Some(Chord {
                        key: b'A',
                        modifiers: ALT,
                    }),
                ), // Alt+A
                (
                    "capture.freeze",
                    Some(Chord {
                        key: b'A',
                        modifiers: ALT | SHIFT,
                    }),
                ), // Alt+Shift+A
                (
                    "capture.live",
                    Some(Chord {
                        key: b'D',
                        modifiers: ALT,
                    }),
                ), // Alt+D
                (
                    "capture.scroll",
                    Some(Chord {
                        key: b'S',
                        modifiers: ALT,
                    }),
                ), // Alt+S
                (
                    "capture.ocr",
                    Some(Chord {
                        key: b'O',
                        modifiers: ALT,
                    }),
                ), // Alt+O
                (
                    "pin.restore-input",
                    Some(Chord {
                        key: b'4',
                        modifiers: CTRL | ALT,
                    }),
                ),
            ],
        };
        for &(action, chord) in overrides {
            policy.bindings.push(Binding {
                action: action.into(),
                chord,
            });
        }
        policy
    }

    /// Match the effective global chords of `policy` against built-in presets, ignoring fullscreen options.
    pub fn detect(policy: &Policy) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| {
            let candidate = preset.policy(policy.fullscreen);
            GLOBAL
                .iter()
                .all(|(id, _)| policy.chord(id) == candidate.chord(id))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcut_policy::Scope;

    #[test]
    fn every_preset_validates_detects_and_preserves_fullscreen_policy() {
        let fullscreen = Fullscreen {
            enabled: true,
            scope: Scope::AllFullscreen,
        };
        for preset in Preset::ALL {
            let policy = preset.policy(fullscreen);
            assert_eq!(policy.validate(), Ok(()), "{preset:?}");
            assert_eq!(policy.fullscreen, fullscreen);
            assert_eq!(Preset::detect(&policy), Some(preset));
        }
        let mut custom = Preset::Snipaste.policy(fullscreen);
        custom.set_chord(
            "capture.record",
            Some(Chord {
                key: b'R',
                modifiers: CTRL | ALT,
            }),
        );
        assert_eq!(custom.validate(), Ok(()));
        assert_eq!(Preset::detect(&custom), None);
        assert_eq!(
            custom.conflict_for(
                "capture.delay",
                Chord {
                    key: b'R',
                    modifiers: CTRL | ALT,
                }
            ),
            Some("capture.record")
        );
        assert_eq!(
            custom.conflict_for(
                "capture.record",
                Chord {
                    key: b'R',
                    modifiers: CTRL | ALT,
                }
            ),
            None
        );
    }
}
