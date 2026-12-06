use super::*;

pub(super) fn fixture(mode: &str) -> Command {
    super::fixture_command(mode)
}

#[test]
fn real_child_owner_handshakes_shuts_down_and_joins() {
    let mut client = Client::start_command(fixture("serve")).unwrap();
    assert!(client.healthy().unwrap());
    assert!(client.join_shutdown().is_err());
    // Invalid local requests consume no sequence numbers and do not poison the session.
    assert!(client.request(Operation::Retire { id: 0 }).is_err());
    assert!(client.healthy().unwrap());
    assert_eq!(
        client.request(Operation::Retire { id: 1 }).unwrap(),
        Status::Rejected
    );
    assert_eq!(
        client.request(Operation::Shutdown).unwrap(),
        Status::Accepted
    );
    client.join_shutdown().unwrap();
    assert!(!client.healthy().unwrap());
    assert!(client.request(Operation::Shutdown).is_err());
}

#[test]
fn failed_handshake_is_reaped_and_child_exit_prevents_new_requests() {
    assert!(Client::start_command(fixture("exit")).is_err());
    let mut client = Client::start_command(fixture("serve")).unwrap();
    // Terminate only this test's empty-registry subprocess, never user applications.
    client.child.kill().unwrap();
    client.child.wait().unwrap();
    assert!(!client.healthy().unwrap());
    assert!(client.request(Operation::Shutdown).is_err());
}

#[test]
fn recovery_child_must_not_inherit_unrelated_event() {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    let security = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: true.into(),
        ..Default::default()
    };
    let event = unsafe {
        OwnedHandle::from_raw_handle(CreateEventW(Some(&security), true, false, None).unwrap().0)
    };
    let mut command = fixture("serve");
    command.env(
        "OTTER_RECOVERY_INHERIT_EVENT",
        (event.as_raw_handle() as usize).to_string(),
    );
    let mut client = Client::start_command(command).unwrap();
    let wait = unsafe { WaitForSingleObject(HANDLE(event.as_raw_handle()), 0) };
    assert_eq!(
        client.request(Operation::Shutdown).unwrap(),
        Status::Accepted
    );
    client.join_shutdown().unwrap();
    assert_eq!(wait, WAIT_TIMEOUT, "Unrelated event must stay unsignalled");
}
