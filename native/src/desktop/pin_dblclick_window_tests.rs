//! Exercise the production HWND router, including read-only restore and idle-only closure.
use super::*;
use otter_core::pin_interaction_policy::{PinDoubleClickAction as Action, PinInteractionPolicy};

unsafe fn inject(f: &Fixture, action: Action) {
    f.state.pin_interaction.set(PinInteractionPolicy {
        double_click_action: action,
        ..Default::default()
    });
}
unsafe fn click(f: &Fixture) {
    let r = f.rect();
    let x = r.x + r.width as i32 / 2;
    let y = r.y + r.height as i32 / 2;
    SendMessageW(
        f.window.0,
        WM_NCLBUTTONDBLCLK,
        Some(WPARAM(HTCAPTION as usize)),
        Some(LPARAM((x as u16 as isize) | ((y as u16 as isize) << 16))),
    );
}
fn desktop(run: impl FnOnce() + Send + 'static) {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| {
        let _apt = Apartment::new().unwrap();
        run();
    });
}
#[test]
fn pin_dblclick_minifies_and_restores_before_policy_or_lock() {
    desktop(|| unsafe {
        for (action, pin, group) in [
            (Action::Close, false, false),
            (Action::None, false, false),
            (Action::Close, true, false),
            (Action::None, false, true),
        ] {
            let f = Fixture::new();
            let before = f.rect();
            click(&f);
            assert!(f.state.canvas.borrow().minified.is_some(), "{action:?}");
            inject(&f, action);
            f.state.pin_locked.set(pin);
            f.state.group_locked.set(group);
            click(&f);
            assert!(IsWindow(Some(f.window.0)).as_bool());
            assert!(
                f.state.canvas.borrow().minified.is_none(),
                "{action:?}/{pin}/{group}"
            );
            assert_eq!(f.rect(), before);
            assert_eq!(
                (f.state.pin_locked.get(), f.state.group_locked.get()),
                (pin, group)
            );
        }
    });
}
#[test]
fn pin_dblclick_close_and_copy_are_blocked_by_pin_and_group_locks() {
    desktop(|| unsafe {
        for action in [Action::Close, Action::CopyAndClose] {
            for pin in [true, false] {
                let f = Fixture::new();
                inject(&f, action);
                f.state.pin_locked.set(pin);
                f.state.group_locked.set(!pin);
                click(&f);
                assert!(IsWindow(Some(f.window.0)).as_bool(), "{action:?}/{pin}");
                assert!(f.state.copy_job.borrow().is_none());
            }
        }
        let f = Fixture::new();
        inject(&f, Action::Close);
        click(&f);
        assert!(!IsWindow(Some(f.window.0)).as_bool());
    });
}
#[test]
fn pin_dblclick_actual_size_round_trip_and_none_do_not_mutate_document() {
    desktop(|| unsafe {
        let f = Fixture::new();
        let old = f.rect();
        let doubled = PinRect {
            width: 16,
            height: 16,
            ..old
        };
        assert!(presentation::apply(f.window.0, &f.state, doubled));
        let start = f.rect();
        assert_eq!((start.width, start.height), (16, 16));
        let revision = f.state.canvas.borrow().editor.revision();
        inject(&f, Action::ToggleActualSize);
        click(&f);
        let sized = f.rect();
        assert_eq!((sized.width, sized.height), (8, 8));
        click(&f);
        assert_eq!(f.rect(), start);
        inject(&f, Action::None);
        click(&f);
        assert_eq!(f.rect(), start);
        assert_eq!(f.state.canvas.borrow().editor.revision(), revision);
        assert!(f.state.canvas.borrow().minified.is_none());
    });
}
#[test]
fn pin_dblclick_navigation_gate_does_not_destroy_edit_mode() {
    desktop(|| unsafe {
        let f = Fixture::new();
        inject(&f, Action::Close);
        f.state.canvas.borrow_mut().select_tool(Tool::Brush);
        click(&f);
        assert!(IsWindow(Some(f.window.0)).as_bool());
        assert_eq!(f.state.canvas.borrow().tool, Tool::Brush);
        assert!(f.state.copy_job.borrow().is_none());
    });
}
