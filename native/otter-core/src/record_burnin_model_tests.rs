use super::*;

#[test]
fn password_and_ordinary_typing_keys_never_pass_safe_shortcut_classifier() {
    let ordinary_vks: Vec<u16> = (0x41..=0x5A)
        .chain(0x30..=0x39)
        .chain(0x60..=0x6F)
        .chain(0xBA..=0xC0)
        .chain(0xDB..=0xDF)
        .chain([0x08, 0x20, 0xE2])
        .collect();
    for shift in [false, true] {
        // CapsLock alone or combined with Shift must still reject all typing keys.
        for vk in ordinary_vks
            .iter()
            .copied()
            .chain([0x14, 0x10, 0x11, 0x12, 0x5B])
        {
            let mods = Modifiers {
                ctrl: false,
                shift,
                alt: false,
                win: false,
            };
            assert!(
                SafeShortcut::classify(vk, mods).is_none(),
                "ordinary/modifier vk {vk:#x} shift={shift} leaked!"
            );
        }
    }
}

#[test]
fn chords_and_function_nav_whitelist_classify_and_merge_repeats() {
    assert_eq!(
        SafeShortcut::classify(
            b'C' as u16,
            Modifiers {
                ctrl: true,
                ..Default::default()
            }
        )
        .unwrap()
        .keys,
        vec!["Ctrl", "C"]
    );
    assert_eq!(
        SafeShortcut::classify(
            b'P' as u16,
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            }
        )
        .unwrap()
        .keys,
        vec!["Ctrl", "Shift", "P"]
    );
    assert_eq!(
        SafeShortcut::classify(
            0x0D,
            Modifiers {
                alt: true,
                ..Default::default()
            }
        )
        .unwrap()
        .keys,
        vec!["Alt", "Enter"]
    );
    assert_eq!(
        SafeShortcut::classify(0x74, Modifiers::default())
            .unwrap()
            .keys,
        vec!["F5"]
    );
    assert_eq!(
        SafeShortcut::classify(0x22, Modifiers::default())
            .unwrap()
            .keys,
        vec!["PgDn"]
    );

    let mut state = BurninState::default();
    let ctrl = Modifiers {
        ctrl: true,
        ..Default::default()
    };
    assert!(!state.push_key(b'S' as u16, Modifiers::default(), 100));
    assert!(state.push_key(b'S' as u16, ctrl, 100));
    assert!(state.push_key(b'S' as u16, ctrl, 350));
    assert!(state.push_key(b'S' as u16, ctrl, 700));
    let snap = state.snapshot(900, 1.0, true, true);
    let cap = snap.keycap.unwrap();
    assert_eq!(cap.keys, vec!["Ctrl", "S"]);
    assert_eq!(cap.repeat, 3);
    assert!((cap.alpha - 1.0).abs() < 1e-4);

    // After 650ms window, repeat count resets to 1.
    assert!(state.push_key(b'S' as u16, ctrl, 1400));
    assert_eq!(
        state.snapshot(1500, 1.0, true, true).keycap.unwrap().repeat,
        1
    );
    assert!(state.snapshot(3300, 1.0, true, true).keycap.is_none());
}

#[test]
fn ripple_ring_caps_at_eight_and_supports_hold_anchor_and_out_of_bounds_coords() {
    let mut state = BurninState::default();
    for i in 0..10 {
        state.push_click(i as f32 * 10.0 - 20.0, 12.0, RippleButton::Left, i * 20);
        state.release_button(RippleButton::Left, i * 20 + 10);
    }
    assert_eq!(state.ripples.len(), MAX_RIPPLES);
    assert_eq!(state.ripples.front().unwrap().start_ms, 40);

    let mut hold = BurninState::default();
    hold.push_click(50.0, 60.0, RippleButton::Right, 100);
    hold.update_cursor(80.0, 90.0);
    let snap = hold.snapshot(400, 1.5, true, false);
    assert_eq!(snap.ripples.len(), 2);
    assert!(snap.ripples[1].hold_anchor);
    assert_eq!((snap.ripples[1].x, snap.ripples[1].y), (80.0, 90.0));
    assert_eq!(snap.ripples[1].bgra, RippleButton::Right.bgra());

    hold.release_button(RippleButton::Right, 700);
    assert!(hold.has_active(800));
    assert!(!hold.has_active(1000));
}
