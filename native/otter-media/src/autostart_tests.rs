use super::*;
use std::cell::{Cell, RefCell};
#[derive(Default)]
struct Memory {
    command: RefCell<Option<Vec<u8>>>,
    approval: RefCell<Option<Vec<u8>>>,
    writes: Cell<usize>,
    fail_approval: Cell<bool>,
    fail_command: Cell<bool>,
}
impl Store for Memory {
    fn command(&self) -> io::Result<Option<Vec<u8>>> {
        Ok(self.command.borrow().clone())
    }
    fn approval(&self) -> io::Result<Option<Vec<u8>>> {
        Ok(self.approval.borrow().clone())
    }
    fn set_command(&self, command: Option<&[u8]>) -> io::Result<()> {
        if self.fail_command.get() {
            return Err(io::Error::other("injected command write failure"));
        }
        self.writes.set(self.writes.get() + 1);
        *self.command.borrow_mut() = command.map(Vec::from);
        Ok(())
    }
    fn write_approval(&self, bytes: &[u8]) -> io::Result<()> {
        if self.fail_approval.get() {
            return Err(io::Error::other("injected approval write failure"));
        }
        *self.approval.borrow_mut() = Some(bytes.to_vec());
        Ok(())
    }
}
#[test]
fn executable_is_quoted_bounded_and_never_a_shell_command() {
    let bytes = command(Path::new("C:\\我的应用\\Otter app\\otter.exe")).unwrap();
    let text = String::from_utf16(
        &bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(text, "\"C:\\我的应用\\Otter app\\otter.exe\"\0");
    for path in ["relative.exe", "C:\\bad\"name.exe", "C:\\bad\nname.exe", ""] {
        assert!(command(Path::new(path)).is_err());
    }
    assert!(command(Path::new(&format!("C:\\{}.exe", "x".repeat(260)))).is_err());
}
#[test]
fn explicit_enable_honors_disabled_state_and_overwrites_other_installations_when_enabled() {
    let store = Memory::default();
    let expected = command(Path::new("C:\\Otter\\otter.exe")).unwrap();
    assert_eq!(status(&store, &expected).unwrap(), Status::Disabled);
    assert_eq!(set(&store, &expected, true).unwrap(), Status::Enabled);
    for flag in [3, 7] {
        *store.approval.borrow_mut() = Some(vec![flag; 12]);
        assert_eq!(status(&store, &expected).unwrap(), Status::Disabled);
        assert_eq!(set(&store, &expected, true).unwrap(), Status::Enabled);
    }
    let other = command(Path::new("C:\\main\\otter.exe")).unwrap();
    *store.command.borrow_mut() = Some(other.clone());
    let writes = store.writes.get();
    assert_eq!(
        status(&store, &expected).unwrap(),
        Status::OtherInstallation
    );
    assert!(set(&store, &expected, false).is_err());
    assert_eq!(store.writes.get(), writes);
    assert_eq!(store.command.borrow().as_ref(), Some(&other));
    assert_eq!(set(&store, &expected, true).unwrap(), Status::Enabled);
    assert_eq!(store.command.borrow().as_ref(), Some(&expected));
}
#[test]
fn partial_approval_failure_is_reported_and_disable_is_idempotent() {
    let store = Memory::default();
    let expected = command(Path::new("C:\\Otter\\otter.exe")).unwrap();
    *store.approval.borrow_mut() = Some(vec![3; 12]);
    store.fail_approval.set(true);
    assert!(set(&store, &expected, true).is_err());
    assert_eq!(status(&store, &expected).unwrap(), Status::Disabled);
    assert_eq!(store.command.borrow().as_ref(), Some(&expected));
    assert_eq!(set(&store, &expected, false).unwrap(), Status::Disabled);
    assert_eq!(set(&store, &expected, false).unwrap(), Status::Disabled);
}

#[test]
fn preferences_startup_snapshot_and_each_rollback_failure_preserve_foreign_disable() {
    for fail_approval in [true, false] {
        let store = Memory::default();
        store.set_command(Some(b"foreign")).unwrap();
        store.write_approval(&[3, 4, 5]).unwrap();
        let before = Snapshot::read(&store).unwrap();
        assert!(!before.enabled_for(b"foreign"));
        let change = before.change_with(&store, b"new", true).unwrap();
        assert!(Snapshot::read(&store).unwrap().enabled_for(b"new"));
        store.fail_approval.set(fail_approval);
        store.fail_command.set(!fail_approval);
        assert!(change.restore(&store).is_err());
        assert_eq!(store.command().unwrap().unwrap(), b"new");
        assert_eq!(
            store.approval().unwrap().unwrap(),
            if fail_approval { APPROVED } else { &[3, 4, 5] }
        );
    }
}

#[test]
fn preferences_startup_rollback_restores_foreign_command_and_refuses_newer_writes() {
    let store = Memory::default();
    store.set_command(Some(b"old")).unwrap();
    store.write_approval(&[3, 4, 5]).unwrap();
    let before = Snapshot::read(&store).unwrap();
    let change = Snapshot::read(&store)
        .unwrap()
        .change_with(&store, b"new", true)
        .unwrap();
    change.restore(&store).unwrap();
    assert!(Snapshot::read(&store).unwrap() == before);
    store.fail_approval.set(true);
    assert!(Snapshot::read(&store)
        .unwrap()
        .change_with(&store, b"new", true)
        .is_err());
    assert!(Snapshot::read(&store).unwrap() == before);
    store.fail_approval.set(false);
    let change = Snapshot::read(&store)
        .unwrap()
        .change_with(&store, b"new", true)
        .unwrap();
    store.set_command(Some(b"other")).unwrap();
    assert!(change.restore(&store).is_err());
    assert!(before.change_with(&store, b"new", true).is_err());
    assert_eq!(store.command().unwrap().unwrap(), b"other");
}
