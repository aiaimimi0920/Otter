use super::*;
fn wait(owner: &mut Owner) -> io::Result<Reply> {
    let handle = owner
        .completion_handle()
        .expect("Pending operation must expose completion handle");
    assert_eq!(
        unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 10000) },
        WAIT_OBJECT_0
    );
    owner.poll().expect("Signaled worker must deliver result")
}
#[test]
fn real_child_async_owner_has_no_idle_worker_and_no_request_queue() {
    let mut owner =
        Owner::start_with(|| Client::start_command(super::super::tests::fixture("serve"))).unwrap();
    assert!(owner.busy());
    assert_eq!(
        owner.request(Operation::Shutdown).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(wait(&mut owner).unwrap(), Reply::Started);
    assert!(!owner.busy());
    assert!(owner.completion_handle().is_none());
    assert!(owner.child_handle().is_some());
    assert!(owner.healthy().unwrap());
    assert!(owner.poll().is_none());
    owner.request(Operation::Retire { id: 1 }).unwrap();
    assert!(owner.busy());
    assert!(owner.child_handle().is_none());
    assert_eq!(
        owner.request(Operation::Shutdown).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(
        wait(&mut owner).unwrap(),
        Reply::Completed(Status::Rejected)
    );
    assert!(owner.healthy().unwrap());
    owner.request(Operation::Shutdown).unwrap();
    assert_eq!(
        wait(&mut owner).unwrap(),
        Reply::Completed(Status::Accepted)
    );
    assert!(!owner.healthy().unwrap());
    let handle = owner.child_handle().unwrap();
    assert_eq!(
        unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 10000) },
        WAIT_OBJECT_0
    );
}
#[test]
fn startup_failure_delivers_once_and_does_not_accept_commands() {
    let mut owner = Owner::start_with(|| Err(io::Error::other("fixture start failure"))).unwrap();
    assert_eq!(
        wait(&mut owner).unwrap_err().to_string(),
        "fixture start failure"
    );
    assert!(!owner.busy());
    assert!(owner.poll().is_none());
    assert!(owner.completion_handle().is_none());
    assert!(owner.child_handle().is_none());
    assert_eq!(
        owner.request(Operation::Shutdown).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
}

#[test]
fn shutdown_ack_has_bounded_exit_wait_and_preserves_child_for_cleanup() {
    let mut owner =
        Owner::start_with(|| Client::start_command(super::super::tests::fixture("shutdown-hang")))
            .unwrap();
    wait(&mut owner).unwrap();
    let original = owner.child_handle().unwrap().as_raw_handle();
    owner.request(Operation::Shutdown).unwrap();
    let result = wait(&mut owner);
    let retained = owner.child_handle().unwrap().as_raw_handle() == original;
    // Reclaim this test's empty-registry helper before assertions, leaving none behind even if the old implementation incorrectly returns Accepted.
    owner.stop_after_restore().unwrap();
    assert_eq!(
        unsafe { WaitForSingleObject(HANDLE(original), 10000) },
        WAIT_OBJECT_0
    );
    assert!(retained);
    let error = result.unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "Recovery child shutdown timed out");
}
#[test]
fn local_request_error_returns_client_without_discarding_owner() {
    let mut owner =
        Owner::start_with(|| Client::start_command(super::super::tests::fixture("serve"))).unwrap();
    wait(&mut owner).unwrap();
    owner.request(Operation::Retire { id: 0 }).unwrap();
    assert!(wait(&mut owner).is_err());
    assert!(owner.healthy().unwrap());
    owner.request(Operation::Shutdown).unwrap();
    assert_eq!(
        wait(&mut owner).unwrap(),
        Reply::Completed(Status::Accepted)
    );
    let handle = owner.child_handle().unwrap();
    assert_eq!(
        unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), 10000) },
        WAIT_OBJECT_0
    );
}

#[test]
fn request_panic_preserves_original_child_but_poisoned_channel_cannot_be_reused() {
    let mut owner =
        Owner::start_with(|| Client::start_command(super::super::tests::fixture("serve"))).unwrap();
    wait(&mut owner).unwrap();
    let original = owner.child_handle().unwrap().as_raw_handle();
    let (ack, received) = std::sync::mpsc::channel();
    owner
        .request_with(move |client| {
            let status = client.request(Operation::Retire { id: 1 })?;
            let _ = ack.send(status);
            panic!("fixture panic after actual acknowledgement");
        })
        .unwrap();
    let result = wait(&mut owner);
    let idle = !owner.busy();
    let retained = owner.child_handle().unwrap().as_raw_handle() == original;
    let health = owner.healthy();
    let reuse = owner
        .request(Operation::Shutdown)
        .map(|()| wait(&mut owner));
    let alive = unsafe { WaitForSingleObject(HANDLE(original), 0) };
    // This fixture has no registered records and may explicitly finish cleanup; production Journal checks all recovery intents.
    owner.stop_after_restore().unwrap();
    assert_eq!(
        unsafe { WaitForSingleObject(HANDLE(original), 10000) },
        WAIT_OBJECT_0
    );
    assert_eq!(received.try_recv().unwrap(), Status::Rejected);
    assert_eq!(
        result.unwrap_err().to_string(),
        "Recovery request worker panicked"
    );
    assert!(idle && retained);
    assert!(!health.unwrap());
    assert!(reuse.unwrap().is_err());
    assert_eq!(alive, WAIT_TIMEOUT);
}
