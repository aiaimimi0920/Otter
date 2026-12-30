use super::*;

#[test]
fn copy_mcp_is_opt_in_conflict_checked_and_clearable() {
    let mut policy = Policy::default();
    let id = "pin.copy-mcp";
    assert_eq!(policy.chord(id), None);
    let chord = Chord {
        key: b'L',
        modifiers: CTRL | SHIFT,
    };
    policy.set_chord(id, Some(chord));
    policy.validate().unwrap();
    assert_eq!(policy.chord(id), Some(chord));
    assert_eq!(policy.conflict_for("pin.export-vault", chord), Some(id));
    for key in [b'P', b'4', b'E'] {
        policy.set_chord(
            id,
            Some(Chord {
                key,
                modifiers: CTRL,
            }),
        );
        assert_eq!(policy.validate(), Err("shortcut_reserved_key"));
    }
    policy.set_chord(id, None);
    assert_eq!(policy.chord(id), None);
    assert!(!policy.bindings.iter().any(|b| b.action == id));
}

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

#[test]
fn legacy_local_chords_survive_new_ocr_and_group_defaults() {
    for (action, key, modifiers) in [
        ("tool.blur", b'4', CTRL | SHIFT),
        ("tool.blur", b'4', CTRL),
        ("tool.spotlight", b'G', CTRL),
    ] {
        let mut policy = Policy::default();
        policy.bindings.push(binding(action, key, modifiers));
        assert_eq!(policy.validate(), Ok(()), "{action} {key} {modifiers}");
        if key == b'G' {
            assert_eq!(policy.chord("pin.group-new"), None);
        }
    }
    assert!(!Chord {
        key: b'4',
        modifiers: CTRL
    }
    .is_valid(false));
    assert!(Chord {
        key: b'4',
        modifiers: CTRL | SHIFT
    }
    .is_valid(false));
}
#[test]
fn pin_group_shortcuts_support_defaults_custom_rebinding_and_conflict_checks() {
    let mut p = Policy::default();
    assert_eq!(
        p.chord("pin.group-new"),
        Some(Chord {
            key: b'G',
            modifiers: CTRL
        })
    );
    assert_eq!(
        p.chord("group.switch-next"),
        Some(Chord {
            key: 0xc0,
            modifiers: CTRL
        })
    );
    assert_eq!(p.chord("group.show-all"), None);

    p.set_chord(
        "pin.group-new",
        Some(Chord {
            key: b'M',
            modifiers: CTRL,
        }),
    );
    p.set_chord(
        "group.show-all",
        Some(Chord {
            key: 0xc0,
            modifiers: CTRL | SHIFT,
        }),
    );
    assert_eq!(p.validate(), Ok(()));
    assert_eq!(
        p.conflict_for(
            "tool.blur",
            Chord {
                key: b'M',
                modifiers: CTRL
            }
        ),
        Some("pin.group-new")
    );
}

#[test]
fn quick_access_shortcut_defaults_unbound_binds_and_detects_conflicts() {
    let mut p = Policy::default();
    assert_eq!(p.chord("capture.quick-access"), None);
    assert!(p.validate().is_ok());

    p.set_chord(
        "capture.quick-access",
        Some(Chord {
            key: b'Q',
            modifiers: CTRL | ALT,
        }),
    );
    assert!(p.validate().is_ok());
    assert_eq!(
        p.chord("capture.quick-access"),
        Some(Chord {
            key: b'Q',
            modifiers: CTRL | ALT,
        })
    );
    assert_eq!(
        p.conflict_for(
            "capture.ocr",
            Chord {
                key: b'Q',
                modifiers: CTRL | ALT,
            },
        ),
        Some("capture.quick-access")
    );

    let legacy_json = r#"{"bindings":[{"action":"capture.region","chord":{"key":49,"modifiers":2}}],"fullscreen":{"enabled":false,"scope":"games_only"}}"#;
    let legacy: Policy = serde_json::from_str(legacy_json).unwrap();
    assert!(legacy.validate().is_ok());
    assert_eq!(legacy.chord("capture.quick-access"), None);
}

#[test]
fn export_vault_shortcut_defaults_unbound_binds_and_detects_conflicts() {
    let mut p = Policy::default();
    assert_eq!(p.chord("pin.export-vault"), None);
    assert!(p.validate().is_ok());

    p.set_chord(
        "pin.export-vault",
        Some(Chord {
            key: b'M',
            modifiers: CTRL,
        }),
    );
    assert_eq!(p.validate(), Ok(()));
    assert_eq!(
        p.chord("pin.export-vault"),
        Some(Chord {
            key: b'M',
            modifiers: CTRL,
        })
    );
    assert_eq!(
        p.conflict_for(
            "pin.group-new",
            Chord {
                key: b'M',
                modifiers: CTRL,
            },
        ),
        Some("pin.export-vault")
    );
}

#[test]
fn extended_global_keys_and_direct_capture_slots() {
    use super::*;
    for key in std::iter::once(0x2c).chain(0x7c..=0x87) {
        let name = if key == 0x2c {
            "PrintScreen".to_owned()
        } else {
            format!("F{}", key - 0x6f)
        };
        for modifiers in 0..=7 {
            let chord = Chord { key, modifiers };
            assert!(chord.is_valid(true), "{chord:?}");
            assert!(!chord.is_valid(false));
            assert!(!Chord {
                key,
                modifiers: modifiers | 8
            }
            .is_valid(true));
            assert!(!Chord {
                key: 0x7b,
                modifiers
            }
            .is_valid(true));
            if modifiers == 0 || modifiers == ALT {
                assert_eq!(
                    chord.label(),
                    format!("{}{name}", if modifiers == 0 { "" } else { "Alt+" })
                );
            }
        }
    }
    assert_eq!(
        &GLOBAL[..15],
        &[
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
        ]
    );
    assert_eq!(
        &GLOBAL[15..],
        &[
            ("capture.screen", 0),
            ("capture.window", 0),
            ("capture.last", 0)
        ]
    );
    for (id, _) in &GLOBAL[15..] {
        assert_eq!(Policy::default().chord(id), None);
    }
}
