//! Differential registration, stale delivery, and controlled Win32 contention without synthesizing user input.
use super::*;

fn chords() -> Chords {
    fixture_defaults().map(|v| v.map(|(_, c)| c))
}
#[test]
fn record_binding_is_opt_in_uses_its_own_command_and_honors_capture_suppression() {
    let mut p = Policy::default();
    assert_eq!(p.chord("capture.record"), None);
    let chord = Chord {
        key: b'9',
        modifiers: 2,
    };
    p.bindings.push(crate::shortcut_policy::Binding {
        action: "capture.record".into(),
        chord: Some(chord),
    });
    p.validate().unwrap();
    assert_eq!(wanted(&p, true, true, false, false)[6], Some(chord));
    assert_eq!(wanted(&p, true, true, true, false)[6], None);
    let mut slots = fixture_defaults();
    slots[6] = Some((995, chord));
    let msg = LPARAM(((u32::from(chord.key) << 16) | u32::from(chord.modifiers)) as isize);
    assert_eq!(
        match_binding(slots, WPARAM(995), msg),
        Some(crate::desktop::record_entry::COMMAND)
    );
    assert_eq!(match_binding(slots, WPARAM(996), msg), None);
}

#[test]
fn swaps_release_first_and_queued_ids_cannot_dispatch_after_rebinding() {
    let mut actual = fixture_defaults();
    let old = actual[0].unwrap();
    let mut want = chords();
    want.swap(0, 2);
    let mut sequence = 500;
    transition(&mut actual, want, true, |i, target, bindings| {
        if let Some(c) = target {
            assert!(!bindings.iter().flatten().any(|(_, held)| *held == c));
            sequence += 1;
            bindings[i] = Some((sequence, c));
        } else {
            bindings[i] = None;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(actual.map(|v| v.map(|(_, c)| c)), want);
    let msg = LPARAM(((u32::from(old.1.key) << 16) | u32::from(old.1.modifiers)) as isize);
    assert_eq!(match_binding(actual, WPARAM(old.0 as usize), msg), None);
    assert_eq!(
        match_binding(actual, WPARAM(actual[2].unwrap().0 as usize), msg),
        Some(super::super::capture_input::LONG_RECORDING)
    );
}

#[test]
fn occupied_primary_aborts_edits_but_restore_registers_other_available_keys() {
    let mut actual = fixture_defaults();
    let mut want = chords();
    want[0].as_mut().unwrap().key = b'9';
    let apply = |i: usize, next: Option<Chord>, slots: &mut Slots| {
        if next.is_some_and(|c| c.key == b'9') {
            return Err(Error::new(E_ACCESSDENIED, "occupied"));
        }
        slots[i] = next.map(|c| (300 + i as i32, c));
        Ok(())
    };
    assert!(transition(&mut actual, want, true, apply).is_err());
    assert_eq!(actual.map(|v| v.map(|(_, c)| c)), chords());
    actual = [None; GLOBAL.len()];
    transition(&mut actual, want, false, apply).unwrap();
    assert_eq!(
        actual.map(|v| v.is_some()),
        [
            false, true, true, false, false, false, false, false, false, false, false, false,
            false, false, false
        ]
    );
}

#[test]
fn rollback_checks_previously_held_auxiliaries_without_requiring_suspended_or_unavailable_slots() {
    let before = chords();
    let mut after = before;
    after[2] = None;
    assert!(!restored(before, after, before));
    assert!(restored(before, after, after)); // the scroll-stop exemption expired
    assert!(restored(after, after, before)); // already occupied before the change
    after[2] = after[1];
    assert!(!restored(before, after, before));
}

#[test]
fn controls_survive_off_and_fullscreen_while_only_active_scroll_is_exempt() {
    let mut p = Policy::default();
    for (i, key) in [(3, b'6'), (4, b'7'), (5, b'8'), (6, b'9'), (7, b'0')] {
        p.bindings.push(crate::shortcut_policy::Binding {
            action: GLOBAL[i].0.into(),
            chord: Some(Chord { key, modifiers: 2 }),
        });
    }
    assert!(p.validate().is_ok());
    for (enabled, suppressed) in [(false, false), (false, true), (true, true)] {
        for scroll in [false, true] {
            assert_eq!(
                wanted(&p, true, enabled, suppressed, scroll).map(|c| c.is_some()),
                [
                    false, false, scroll, false, true, true, false, false, false, false, false,
                    false, false, false, false
                ]
            );
            assert_eq!(
                wanted(&p, false, enabled, suppressed, scroll),
                [None; GLOBAL.len()]
            );
        }
    }
}
#[test]
fn freeze_is_a_distinct_suppressible_chord_and_rejects_stale_messages() {
    let policy = Policy::default();
    let chord = wanted(&policy, true, true, false, false)[10].unwrap();
    assert_eq!(chord.label(), "Ctrl+Shift+1");
    let mut slots = fixture_defaults();
    slots[10] = Some((996, chord));
    let lp = LPARAM((49 << 16) | 6);
    assert_eq!(
        match_binding(slots, WPARAM(996), lp),
        Some(super::super::capture_input::FROZEN)
    );
    assert_eq!(match_binding(slots, WPARAM(995), lp), None);
    assert_eq!(
        match_binding(slots, WPARAM(996), LPARAM((49 << 16) | 2)),
        None
    );
    assert_eq!(wanted(&policy, true, true, true, false)[10], None);
}
#[test]
fn whiteboard_binding_is_unbound_until_explicit_registration_and_rejects_stale_delivery() {
    let mut p = Policy::default();
    assert_eq!(wanted(&p, true, true, false, false)[7], None);
    let chord = Chord {
        key: b'0',
        modifiers: 2,
    };
    p.bindings.push(crate::shortcut_policy::Binding {
        action: "canvas.whiteboard".into(),
        chord: Some(chord),
    });
    p.validate().unwrap();
    assert_eq!(wanted(&p, true, true, false, false)[7], Some(chord));
    let mut slots = fixture_defaults();
    let msg = LPARAM(((u32::from(chord.key) << 16) | 2) as isize);
    assert_eq!(match_binding(slots, WPARAM(991), msg), None);
    slots[7] = Some((991, chord));
    assert_eq!(
        match_binding(slots, WPARAM(991), msg),
        Some(super::super::whiteboard_overlay::COMMAND)
    );
    assert_eq!(match_binding(slots, WPARAM(992), msg), None);
}

#[test]
fn silent_ocr_and_quick_save_slots_bind_and_route_when_registered() {
    let mut p = Policy::default();
    assert_eq!(wanted(&p, true, true, false, false)[8], None);
    assert_eq!(wanted(&p, true, true, false, false)[9], None);
    let ocr = Chord {
        key: b'T',
        modifiers: crate::shortcut_policy::CTRL | crate::shortcut_policy::ALT,
    };
    let save = Chord {
        key: b'S',
        modifiers: crate::shortcut_policy::CTRL | crate::shortcut_policy::ALT,
    };
    p.bindings.push(crate::shortcut_policy::Binding {
        action: "capture.ocr".into(),
        chord: Some(ocr),
    });
    p.bindings.push(crate::shortcut_policy::Binding {
        action: "capture.quick-save".into(),
        chord: Some(save),
    });
    p.validate().unwrap();
    let desired = wanted(&p, true, true, false, false);
    assert_eq!((desired[8], desired[9]), (Some(ocr), Some(save)));
    let mut slots = fixture_defaults();
    slots[8] = Some((993, ocr));
    slots[9] = Some((994, save));
    let msg_for = |c: Chord| LPARAM(((u32::from(c.key) << 16) | u32::from(c.modifiers)) as isize);
    assert_eq!(
        match_binding(slots, WPARAM(993), msg_for(ocr)),
        Some(super::super::capture_input::SILENT_OCR)
    );
    assert_eq!(
        match_binding(slots, WPARAM(994), msg_for(save)),
        Some(super::super::capture_input::QUICK_SAVE)
    );
    assert_eq!(match_binding(slots, WPARAM(995), msg_for(ocr)), None);
}

#[test]
fn quick_access_slot_binds_and_routes_when_registered() {
    let mut p = Policy::default();
    assert_eq!(wanted(&p, true, true, false, false)[13], None);
    let chord = Chord {
        key: b'Q',
        modifiers: crate::shortcut_policy::CTRL | crate::shortcut_policy::ALT,
    };
    p.set_chord("capture.quick-access", Some(chord));
    p.validate().unwrap();
    assert_eq!(wanted(&p, true, true, false, false)[13], Some(chord));
    let mut slots = fixture_defaults();
    slots[13] = Some((997, chord));
    let msg = LPARAM(((u32::from(chord.key) << 16) | u32::from(chord.modifiers)) as isize);
    assert_eq!(
        match_binding(slots, WPARAM(997), msg),
        Some(super::super::capture_input::QUICK_ACCESS)
    );
}

#[test]
fn real_hotkey_rollback_releases_unsaved_keys_and_keeps_old_auxiliary() {
    use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
    unsafe {
        let create = || {
            crate::desktop::Window(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("Otter shortcut test"),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            )
        };
        let (host, competitor) = (create(), create());
        let mods = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        // Keep the first chord with a different HWND. Probe for available
        // temporary combinations rather than unregistering another app's keys.
        let mut keys = Vec::new();
        for key in (0x70..=0x7au8).filter(|k| *k != 0x73) {
            let id = 800 + i32::from(key);
            if RegisterHotKey(Some(competitor.0), id, mods, u32::from(key)).is_ok() {
                if !keys.is_empty() {
                    UnregisterHotKey(Some(competitor.0), id).unwrap();
                }
                keys.push(Chord { key, modifiers: 7 });
                if keys.len() == 3 {
                    break;
                }
            }
        }
        assert_eq!(keys.len(), 3, "three temporary test chords required");
        let state = State::new(None, false).unwrap();
        state.hotkey_enabled.set(true);
        let policy = |primary, auxiliary| Policy {
            bindings: GLOBAL
                .iter()
                .enumerate()
                .map(|(i, (id, _))| crate::shortcut_policy::Binding {
                    action: (*id).into(),
                    chord: match i {
                        0 => Some(primary),
                        1 => auxiliary,
                        _ => None,
                    },
                })
                .collect(),
            ..Default::default()
        };
        let old = policy(keys[0], Some(keys[1]));
        state.shortcut_policy.replace(old.clone());
        resume(host.0, &state).unwrap();
        let before = held(&state);
        assert_eq!(&before[..2], &[None, Some(keys[1])]);
        state.shortcut_policy.replace(policy(keys[2], None));
        configure(host.0, &state, true).unwrap();
        state.shortcut_policy.replace(old);
        resume(host.0, &state).unwrap();
        assert!(recovered(&state, before));
        assert_eq!(held(&state), before);
        RegisterHotKey(Some(competitor.0), 1100, mods, keys[2].key.into()).unwrap();
        assert!(RegisterHotKey(Some(competitor.0), 1101, mods, keys[1].key.into()).is_err());
        close(host.0, &state);
    }
}

#[test]
fn preferences_reject_missing_changed_auxiliary_but_allow_suspended_keys() {
    let previous = Policy::default();
    let mut next = previous.clone();
    let id = GLOBAL[1].0;
    next.bindings.retain(|b| b.action != id);
    next.bindings.push(crate::shortcut_policy::Binding {
        action: id.into(),
        chord: Some(Chord {
            key: b'9',
            modifiers: 7,
        }),
    });
    let desired = wanted(&next, true, true, false, false);
    let mut actual = desired;
    actual[1] = None;
    assert!(!bindings_held(&previous, &next, desired, actual));
    let suspended = wanted(&next, true, true, true, false);
    assert!(bindings_held(&previous, &next, suspended, suspended));
    assert!(bindings_held(&previous, &previous, desired, actual));
}
