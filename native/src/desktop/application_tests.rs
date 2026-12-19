use super::*;

#[test]
fn failed_exit_wakeup_does_not_leave_a_latent_exit_request() {
    let state = State::new(None, false).unwrap();
    for _ in 0..2 {
        assert!(unsafe { request_exit(HWND(-2isize as *mut _), &state) }.is_err());
        assert!(!state.exit_requested.get());
    }
}

#[test]
fn failed_notification_clears_request_and_modal_request_is_ignored() {
    let state = State::new(None, false).unwrap();
    state.file_dialog.set(true);
    unsafe {
        request(HWND::default(), &state).unwrap();
    }
    assert!(!state.new_window.get());
    state.file_dialog.set(false);
    // HWND -2 is not a valid target; NULL denotes a thread message and cannot serve as a failure fixture.
    assert!(unsafe { request(HWND(-2isize as *mut _), &state) }.is_err());
    assert!(!state.new_window.get());
}
