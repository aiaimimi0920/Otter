//! Verify traversal without a desktop first. The separate HWND case exercises
//! actual key routing, EN_SETFOCUS, button actions and Shift state in isolation.
use super::{
    super::{
        preferences_beautify_modal_layout::{MSlot, MOD_H, MOD_W},
        preferences_layout::{Draft, EditSlot, WIN_H, WIN_W},
        preferences_watermark_modal_layout::{WM_H, WM_W},
        Poll, Session,
    },
    Stop::{Button, Edit},
    *,
};
use crate::app_settings_document::{ProxyMode, SavedHeader};
use otter_core::wave3_prefs::VaultImageFormat;
use windows::Win32::Foundation::{LPARAM, WPARAM};

fn draft() -> Draft {
    let mut draft = Draft {
        general: Default::default(),
        watermark: Default::default(),
        interactions: Default::default(),
        naming: Default::default(),
        cache: Default::default(),
        recycle: Default::default(),
        shortcuts: Default::default(),
        runtime_prefs: Default::default(),
        storage_stats: Default::default(),
        restart_for_update: None,
    };
    draft.runtime_prefs.auto_update = false;
    draft.watermark.position = 0;
    draft.watermark.enabled = false;
    draft
}

#[test]
fn shortcut_recorder_accepts_snapshot_release_and_extended_keys_but_rejects_conflicts() {
    use super::super::{preferences_shortcuts_catalog::CATALOG, preferences_window::create_window};
    use crate::shortcut_policy::Chord;
    use windows::Win32::UI::{Input::KeyboardAndMouse::SetKeyboardState, WindowsAndMessaging::*};
    otter_desktop_kit::private_desktop::with_private_input_desktop(|| unsafe {
        SetKeyboardState(&[0; 256]).unwrap();
        let (hwnd, shared) =
            create_window(HWND::default(), Page::Shortcuts, None, draft()).unwrap();
        let _window = otter_desktop_kit::host_apartment::Window(hwnd);
        let slot = |action| {
            CATALOG
                .iter()
                .position(|e| e.policy_action() == Some((action, true)))
                .unwrap()
        };
        for (msg, key) in [
            (WM_KEYUP, 0x2c),
            (WM_SYSKEYUP, 0x2c),
            (WM_KEYDOWN, 0x7c),
            (WM_KEYDOWN, 0x87),
        ] {
            let chord = Chord { key, modifiers: 0 };
            {
                let mut host = shared.borrow_mut();
                // Simulate an already-held slot so this test never registers a real system key.
                host.state
                    .initial
                    .shortcuts
                    .set_chord("capture.screen", Some(chord));
                host.state.draft.shortcuts.set_chord("capture.screen", None);
                host.state.armed_slot = Some(slot("capture.screen"));
            }
            SendMessageW(hwnd, WM_KEYUP, Some(WPARAM(0x7c)), None);
            assert!(shared.borrow().state.armed_slot.is_some());
            SendMessageW(hwnd, msg, Some(WPARAM(key as usize)), None);
            assert_eq!(
                shared
                    .borrow()
                    .state
                    .draft
                    .shortcuts
                    .chord("capture.screen"),
                Some(chord)
            );
            shared.borrow_mut().state.armed_slot = Some(slot("capture.window"));
            SendMessageW(hwnd, msg, Some(WPARAM(key as usize)), None);
            let host = shared.borrow();
            assert!(host.state.status_is_error && host.state.armed_slot.is_some());
            assert_eq!(host.state.draft.shortcuts.chord("capture.window"), None);
            assert_eq!(
                host.state.draft.shortcuts.chord("capture.screen"),
                Some(chord)
            );
        }
    });
}

fn client(dpi: u32, w: i32, h: i32) -> RECT {
    RECT {
        right: px(dpi, w),
        bottom: px(dpi, h),
        ..Default::default()
    }
}

#[test]
fn naming_tab_and_shift_tab_reveal_culled_buttons_and_native_fields_in_order() {
    let mut expected: Vec<_> = (0..7).map(|i| Button(Hit::Tab(i))).collect();
    expected.extend([
        Button(Hit::Close),
        Button(Hit::NamingPresetSelect),
        Button(Hit::NamingReset),
        Edit(EditSlot::NameSave as usize),
        Edit(EditSlot::NameDrag as usize),
        Edit(EditSlot::NameClip as usize),
        Edit(EditSlot::NameTitleLen as usize),
    ]);
    expected.extend((0..10).map(|i| Button(Hit::NamingChip(i))));
    expected.extend([
        Edit(EditSlot::VaultDir as usize),
        Button(Hit::VaultBrowse),
        Button(Hit::VaultPresetObsidian),
        Button(Hit::VaultPresetMarkdown),
        Edit(EditSlot::VaultTemplate as usize),
        Button(Hit::VaultFmtPng),
        Button(Hit::VaultFmtWebp),
        Button(Hit::Cancel),
        Button(Hit::Apply),
    ]);
    for dpi in [48, 96, 120, 144, 192] {
        let rc = client(dpi, WIN_W, WIN_H);
        let mut state = PrefsState::new(Page::Naming, draft());
        let initial = compute_layout(&state, rc, dpi);
        assert!(initial.scroll_thumb.is_some());
        assert!(initial
            .edits
            .iter()
            .any(|e| e.slot == EditSlot::VaultTemplate && !e.visible));
        for reverse in [false, true] {
            let mut from = if reverse {
                expected[0]
            } else {
                *expected.last().unwrap()
            };
            for i in 0..expected.len() {
                let to = expected[if reverse { expected.len() - i - 1 } else { i }];
                let (next, scroll) =
                    page_target(&state, rc, dpi, Key::Tab(Some(from), reverse)).unwrap();
                assert_eq!(next, to, "{dpi} DPI from {from:?}, reverse={reverse}");
                state.scroll = scroll;
                let lay = compute_layout(&state, rc, dpi);
                match next {
                    Edit(slot) => assert!(lay
                        .edits
                        .iter()
                        .any(|e| e.slot as usize == slot && e.visible)),
                    Button(hit) => {
                        let b = lay.rect_of(hit).unwrap();
                        assert_eq!(
                            lay.hit_test((b.left + b.right) / 2, (b.top + b.bottom) / 2),
                            Some(hit)
                        );
                    }
                }
                from = next;
            }
        }
    }
}

#[test]
fn network_tab_order_tracks_custom_mode_and_rejects_stale_protocol_activation() {
    let mut state = PrefsState::new(Page::Network, draft());
    let rc = client(96, WIN_W, WIN_H);
    for mode in [ProxyMode::Custom, ProxyMode::Disabled, ProxyMode::System] {
        state.draft.runtime_prefs.proxy.mode = mode;
        let order = page_order(&compute_layout(&state, rc, 96));
        let prev = order.next(Some(Button(Hit::Cancel)), true).unwrap().0;
        let address = Edit(EditSlot::NetAddress as usize);
        if mode == ProxyMode::Custom {
            assert_eq!(prev, address);
            assert_eq!(
                order.next(Some(address), true).unwrap().0,
                Button(Hit::NetProtoSelect)
            );
        } else {
            assert_eq!(prev, Button(Hit::NetModeSelect));
            assert_eq!(
                page_target(&state, rc, 96, Key::Tab(None, false)),
                Some((prev, 0))
            );
            assert!(order.target(Key::Press(Hit::NetProtoSelect)).is_none());
            assert!(!order.0.iter().any(|&(s, _)| s == address));
        }
    }
}

#[test]
fn sheet_focus_order_tracks_dynamic_fields_segments_and_disabled_controls() {
    let draft = draft();
    let presets = draft.general.beautify_presets;
    let mut mark = draft.watermark;
    for dpi in [96, 120, 144, 192] {
        let rc = client(dpi, MOD_W, MOD_H);
        let m = beautify(&MLayout::compute(
            &presets.active_slot().template,
            &presets,
            rc,
            dpi,
        ));
        let mut next = Button(MHit::Header(2));
        for target in [
            Edit(MSlot::Padding as usize),
            Edit(MSlot::Radius as usize),
            Edit(MSlot::Strength as usize),
            Button(MHit::Cancel),
            Button(MHit::Confirm),
            Button(MHit::Close),
        ] {
            assert_eq!(m.next(Some(next), false).unwrap().0, target);
            assert_eq!(m.next(Some(target), true).unwrap().0, next);
            next = target;
        }
        let rc = client(dpi, WM_W, WM_H);
        for position in [0, 4] {
            mark.position = position;
            let w = watermark(&WLayout::compute(0, &mark, rc, dpi), false, false, false);
            let field = Edit(WSlot::VisPattern as usize);
            assert_eq!(
                w.next(Some(field), false).unwrap().0,
                Button(WHit::VisChip(0))
            );
            assert_eq!(
                w.next(Some(field), true).unwrap().0,
                Button(WHit::VisToggle)
            );
            assert_eq!(
                w.0.iter()
                    .any(|&(s, _)| s == Edit(WSlot::VisAngle as usize)),
                position == 0
            );
            assert!(w.target(Key::Press(WHit::SaveDefault)).is_none());
        }
        let inv = WLayout::for_context(1, &mark, rc, dpi, true);
        let w = watermark(&inv, true, false, false);
        assert!(w.target(Key::Press(WHit::InvStr(0))).is_none());
        assert_eq!(
            w.next(Some(Button(WHit::InvAlg(2))), false).unwrap().0,
            Edit(WSlot::InvPayload as usize)
        );
        assert_eq!(
            w.next(Some(Button(WHit::Confirm)), true).unwrap().0,
            Button(WHit::SaveDefault)
        );
        let det = WLayout::compute(2, &mark, rc, dpi);
        let busy = watermark(&det, false, true, false);
        assert_eq!(
            busy.next(Some(Button(WHit::Close)), false).unwrap().0,
            Edit(WSlot::DetOut as usize)
        );
        let ready = watermark(&det, false, false, true);
        assert_eq!(
            ready
                .next(Some(Edit(WSlot::DetOut as usize)), true)
                .unwrap()
                .0,
            Button(WHit::DetCopy)
        );
    }
}

unsafe fn press(session: &mut Session, key: VIRTUAL_KEY, reverse: bool) -> bool {
    struct Restore([u8; 256]);
    impl Drop for Restore {
        fn drop(&mut self) {
            unsafe { SetKeyboardState(&self.0).unwrap() };
        }
    }
    let mut original = [0; 256];
    GetKeyboardState(&mut original).unwrap();
    let _restore = Restore(original);
    let mut keys = [0; 256];
    keys[VK_SHIFT.0 as usize] = if reverse { 0x80 } else { 0 };
    SetKeyboardState(&keys).unwrap();
    session.translate(&MSG {
        hwnd: GetFocus(),
        message: WM_KEYDOWN,
        wParam: WPARAM(key.0 as usize),
        lParam: LPARAM(1),
        ..Default::default()
    })
}

#[test]
fn preferences_focus_window_routes_edit_and_button_keys_on_both_pages_and_sheets() {
    otter_desktop_kit::private_desktop::with_private_input_desktop(|| unsafe {
        let mut before = draft();
        before.runtime_prefs.proxy.mode = ProxyMode::Custom;
        before.runtime_prefs.vault_export.format = VaultImageFormat::Webp;
        before
            .general
            .beautify_presets
            .active_slot_mut()
            .template
            .header = SavedHeader::None;
        let mut s = Session::open(
            HWND::default(),
            Page::Naming,
            None,
            before,
            None,
            Default::default(),
            true,
        )
        .unwrap();
        let root = s.hwnd;
        let save = s.host.borrow().edits[EditSlot::NameSave as usize];
        assert!(press(&mut s, VK_TAB, false));
        assert_eq!(GetFocus(), save);
        assert!(!press(&mut s, VK_SPACE, false));
        assert!(press(&mut s, VK_TAB, false));
        assert_eq!(
            GetFocus(),
            s.host.borrow().edits[EditSlot::NameDrag as usize]
        );
        assert!(press(&mut s, VK_TAB, true));
        assert_eq!(GetFocus(), save);
        for _ in 0..32 {
            if GetFocus() == s.host.borrow().edits[EditSlot::VaultTemplate as usize] {
                break;
            }
            assert!(press(&mut s, VK_TAB, false));
        }
        assert_eq!(
            GetFocus(),
            s.host.borrow().edits[EditSlot::VaultTemplate as usize]
        );
        assert!(s.host.borrow().state.scroll > 0 && IsWindowVisible(GetFocus()).as_bool());
        assert!(press(&mut s, VK_TAB, false));
        assert_eq!(GetFocus(), root);
        assert_eq!(s.host.borrow().key_hit, Some(Hit::VaultFmtPng));
        assert!(press(&mut s, VK_RETURN, false));
        assert_eq!(
            s.host
                .borrow()
                .state
                .draft
                .runtime_prefs
                .vault_export
                .format,
            VaultImageFormat::Png
        );
        assert!(!s.host.borrow().state.done);
        s.focus_page(Page::Network, true);
        assert!(press(&mut s, VK_TAB, false));
        assert_eq!(
            GetFocus(),
            s.host.borrow().edits[EditSlot::NetAddress as usize]
        );
        assert!(press(&mut s, VK_TAB, true));
        assert_eq!(s.host.borrow().key_hit, Some(Hit::NetProtoSelect));
        assert!(press(&mut s, VK_SPACE, false));
        assert_eq!(
            s.host.borrow_mut().pending_popup.take().unwrap().0,
            Hit::NetProtoSelect
        );

        s.focus_page(Page::General, true);
        s.host
            .borrow_mut()
            .handle_hit(root, Hit::BeautifyConfig, RECT::default());
        assert!(matches!(s.poll(), Poll::Open));
        let sheet = s.beautify.as_ref().unwrap().hwnd();
        let pad = GetDlgItem(Some(sheet), MSlot::Padding.id()).unwrap();
        let _ = SetFocus(Some(pad));
        assert!(press(&mut s, VK_TAB, true));
        assert_eq!(GetFocus(), sheet);
        assert!(press(&mut s, VK_SPACE, false));
        assert!(press(&mut s, VK_TAB, false));
        assert_eq!(GetFocus(), pad);
        assert!(press(&mut s, VK_RETURN, false));
        assert!(matches!(s.poll(), Poll::Open));
        assert_eq!(
            s.host
                .borrow()
                .state
                .draft
                .general
                .beautify_presets
                .active_slot()
                .template
                .header,
            SavedHeader::Windows
        );

        s.host
            .borrow_mut()
            .handle_hit(root, Hit::WmConfig, RECT::default());
        assert!(matches!(s.poll(), Poll::Open));
        let sheet = s.watermark.as_ref().unwrap().hwnd();
        let pattern = GetDlgItem(Some(sheet), WSlot::VisPattern.id()).unwrap();
        let _ = SetFocus(Some(pattern));
        assert!(press(&mut s, VK_TAB, true));
        assert_eq!(GetFocus(), sheet);
        assert!(press(&mut s, VK_RETURN, false));
        assert!(matches!(s.poll(), Poll::Open) && s.watermark.is_some());
        assert!(press(&mut s, VK_TAB, false));
        assert_eq!(GetFocus(), pattern);
        assert!(press(&mut s, VK_RETURN, false));
        assert!(matches!(s.poll(), Poll::Open));
        assert!(s.watermark.is_none() && s.host.borrow().state.draft.watermark.enabled);
    });
}
