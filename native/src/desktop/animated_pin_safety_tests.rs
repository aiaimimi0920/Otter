//! Private HWND regressions for static fast paths and latest-wins / publication boundaries.
use super::*;
use desktop::{pin_anim_player as player, pin_anim_replay::Replay};
use std::time::Duration;

#[test]
fn animated_pin_static_dispatch_does_not_borrow_animation_or_arm_timers() {
    desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let fixture = Fixture::new(true);
        assert!(!fixture.state.anim_active.get());
        let slot = fixture.state.anim_pin.borrow_mut();
        for msg in [WM_NULL, WM_GETICON, WM_ERASEBKGND] {
            SendMessageW(fixture.owner.0, msg, None, None);
            assert!(
                fixture.state.error.borrow().is_none(),
                "static message {msg}"
            );
        }
        assert!(slot.is_none());
    });
}

#[test]
fn animated_pin_old_error_cancel_and_wrong_generation_do_not_consume_latest_seek() {
    desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let fixture = Fixture::with_state(State::from_prepared(document()).unwrap());
        let h = fixture.owner.0;
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        player::update(h, &fixture.state, Some(false), None);
        for (cancelled, target) in [(false, 2), (true, 3)] {
            let worker = Replay::completed(1, cancelled, Err("obsolete decode failure".into()));
            let id = worker.id;
            {
                let mut anim = fixture.state.anim_pin.borrow_mut();
                let s = anim.as_mut().unwrap();
                s.wanted = Some((target, false));
                s.worker = Some(worker);
            }
            SendMessageW(h, player::COMPLETE, Some(WPARAM(id + 10000)), None);
            assert_eq!(
                fixture.state.anim_pin.borrow().as_ref().unwrap().wanted,
                Some((target, false))
            );
            SendMessageW(h, player::COMPLETE, Some(WPARAM(id)), None);
            expect(&fixture, target, false);
            assert!(fixture
                .state
                .anim_pin
                .borrow()
                .as_ref()
                .unwrap()
                .worker
                .is_none());
        }
    });
}

#[test]
fn animated_pin_copy_rechecks_original_permission_after_pause_or_edit() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use desktop::copy_job::{self, contention_tests as board};
        let _apartment = Apartment::new().unwrap();
        let _board = board::isolated_board_guard();
        let fixture = Fixture::with_state(State::from_prepared(document()).unwrap());
        let h = fixture.owner.0;
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        copy_job::start(h, &fixture.state);
        board::finish_preparation(&fixture.state);
        SendMessageW(h, WM_TIMER, Some(WPARAM(copy_job::TIMER)), None);
        let mut original = Vec::new();
        fixture
            .state
            .anim_pin
            .borrow()
            .as_ref()
            .unwrap()
            .sequence
            .original()
            .write_to(&mut original, &|| false)
            .unwrap();
        for edit in [false, true] {
            player::update(h, &fixture.state, Some(true), None);
            let (entered, release) = board::hold_next();
            copy_job::start(h, &fixture.state);
            entered.recv_timeout(Duration::from_secs(10)).unwrap();
            if edit {
                fixture.state.canvas.borrow_mut().normal_opacity = 0.5;
            } else {
                player::update(h, &fixture.state, Some(false), None);
            }
            release.send(()).unwrap();
            board::finish_preparation(&fixture.state);
            SendMessageW(h, WM_TIMER, Some(WPARAM(copy_job::TIMER)), None);
            board::expect_animation_formats(1, [2, 1, 11, 255], Some(&original));
            assert!(fixture.state.copy_job.borrow().is_none());
        }
    });
}

#[test]
fn animated_pin_hud_scrub_and_modifier_keys_preserve_drag_and_selection_priority() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use otter_core::anim_playback_model::{Layout, Part};
        let _apartment = Apartment::new().unwrap();
        let fixture = Fixture::with_state(State::from_prepared(document()).unwrap());
        let h = fixture.owner.0;
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        player::update(h, &fixture.state, Some(false), None);
        let mut bounds = RECT::default();
        GetClientRect(h, &mut bounds).unwrap();
        let scale = windows::Win32::UI::HiDpi::GetDpiForWindow(h) as f32 / 96.0;
        let layout =
            Layout::new(bounds.right as f32 / scale, bounds.bottom as f32 / scale).unwrap();
        let (_, track) = layout.parts().find(|p| p.0 == Part::Track).unwrap();
        let point = |fraction: f32| {
            let x = ((track.x + 6.0 + (track.w - 12.0) * fraction) * scale) as i32;
            let y = ((track.y + track.h / 2.0) * scale) as i32;
            LPARAM(((y & 0xffff) << 16 | (x & 0xffff)) as isize)
        };
        for held in [VK_CONTROL, VK_SHIFT] {
            let _key = Keys::held(&[held]);
            assert!(desktop::pin_anim_input::dispatch(
                h,
                &fixture.state,
                WM_LBUTTONDOWN,
                WPARAM(0),
                point(1.0)
            )
            .is_none());
        }
        let _key = Keys::held(&[]);
        SendMessageW(h, WM_LBUTTONDOWN, None, Some(point(0.5)));
        assert!(fixture.state.anim_pin.borrow().as_ref().unwrap().scrub);
        SendMessageW(h, WM_MOUSEMOVE, None, Some(point(1.0)));
        SendMessageW(h, WM_LBUTTONUP, None, Some(point(1.0)));
        expect(&fixture, 3, false);
        assert!(!fixture.state.anim_pin.borrow().as_ref().unwrap().scrub);
        assert_ne!(GetCapture(), h);
    });
}
