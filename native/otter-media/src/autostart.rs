//! Current-user login startup; writes require explicit menu actions, allowing explicit enable to overwrite another Otter installation's entry.
use std::{io, path::Path};
#[path = "autostart_registry.rs"]
pub mod registry;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Disabled,
    Enabled,
    OtherInstallation,
}
trait Store {
    fn command(&self) -> io::Result<Option<Vec<u8>>>;
    fn approval(&self) -> io::Result<Option<Vec<u8>>>;
    fn set_command(&self, command: Option<&[u8]>) -> io::Result<()>;
    fn write_approval(&self, bytes: &[u8]) -> io::Result<()>;
    fn approve(&self) -> io::Result<()> {
        self.write_approval(APPROVED)
    }
}
fn command(executable: &Path) -> io::Result<Vec<u8>> {
    let path = executable.to_str().ok_or_else(invalid)?;
    if !executable.is_absolute() || path.contains(['"', '\0', '\r', '\n']) {
        return Err(invalid());
    }
    let command = format!("\"{path}\"");
    // Run command lines are limited to 260 characters, without cmd/PowerShell expansion or interpretation.
    if command.encode_utf16().count() > 260 {
        return Err(invalid());
    }
    Ok(command
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect())
}
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Invalid startup executable path",
    )
}
fn status(store: &impl Store, expected: &[u8]) -> io::Result<Status> {
    let Some(actual) = store.command()? else {
        return Ok(Status::Disabled);
    };
    if actual != expected {
        return Ok(Status::OtherInstallation);
    }
    let approval = store.approval()?;
    Ok(
        if approval
            .as_deref()
            .and_then(|bytes| bytes.first())
            .is_some_and(|value| matches!(value, 3 | 7))
        {
            Status::Disabled
        } else {
            Status::Enabled
        },
    )
}
fn set(store: &impl Store, expected: &[u8], enabled: bool) -> io::Result<Status> {
    if !enabled && status(store, expected)? == Status::OtherInstallation {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Startup belongs to another Otter installation",
        ));
    }
    if enabled {
        // Read approval entries first so read errors leave no partial writes; report subsequent write failure without fabricated rollback success.
        let approval = store.approval()?;
        store.set_command(Some(expected))?;
        if approval.is_some() {
            store.approve()?;
        }
    } else {
        store.set_command(None)?;
    }
    let actual = status(store, expected)?;
    if actual
        != if enabled {
            Status::Enabled
        } else {
            Status::Disabled
        }
    {
        return Err(io::Error::other("Startup state changed during update"));
    }
    Ok(actual)
}
const APPROVED: &[u8] = &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

// Keep the actual bytes, not just Enabled/Disabled: a different installation or
// a disabled StartupApproved value must survive a later settings-save failure.
#[derive(PartialEq, Eq)]
pub struct Snapshot {
    command: Option<Vec<u8>>,
    approval: Option<Vec<u8>>,
}
impl Snapshot {
    fn read(store: &impl Store) -> io::Result<Self> {
        Ok(Self {
            command: store.command()?,
            approval: store.approval()?,
        })
    }
    pub fn current() -> io::Result<Self> {
        Self::read(&registry::Registry)
    }
    pub fn enabled_for_current_exe(&self) -> io::Result<bool> {
        Ok(self.enabled_for(&command(&std::env::current_exe()?)?))
    }
    fn enabled_for(&self, exe: &[u8]) -> bool {
        self.command.as_deref() == Some(exe)
            && !matches!(
                self.approval.as_deref().and_then(|a| a.first()),
                Some(3 | 7)
            )
    }
    pub fn change(self, enabled: bool) -> io::Result<Change> {
        self.change_with(
            &registry::Registry,
            &command(&std::env::current_exe()?)?,
            enabled,
        )
    }
    fn change_with(self, store: &impl Store, exe: &[u8], enabled: bool) -> io::Result<Change> {
        if self != Self::read(store)? {
            return Err(io::Error::other("Startup entry changed during editing"));
        }
        let installed = Self {
            command: enabled.then(|| exe.to_vec()),
            approval: if enabled {
                self.approval.as_ref().map(|_| APPROVED.to_vec())
            } else {
                self.approval.clone()
            },
        };
        let change = Change {
            before: self,
            installed,
        };
        if !enabled
            && change
                .before
                .command
                .as_deref()
                .is_some_and(|cmd| cmd != exe)
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Startup belongs to another Otter installation",
            ));
        }
        if let Err(error) = change.install(store) {
            if let Err(rollback) = change.restore(store) {
                return Err(io::Error::other(format!(
                    "{error}; startup rollback: {rollback}"
                )));
            }
            return Err(error);
        }
        Ok(change)
    }
}
pub struct Change {
    before: Snapshot,
    installed: Snapshot,
}
impl Change {
    fn install(&self, store: &impl Store) -> io::Result<()> {
        store.set_command(self.installed.command.as_deref())?;
        if self.before.approval != self.installed.approval {
            if store.approval()? != self.before.approval {
                return Err(io::Error::other("Startup approval changed during update"));
            }
            store.approve()?;
        }
        if Snapshot::read(store)? != self.installed {
            return Err(io::Error::other("Startup entry changed during update"));
        }
        Ok(())
    }
    pub fn rollback(self) -> io::Result<()> {
        self.restore(&registry::Registry)
    }
    fn restore(self, store: &impl Store) -> io::Result<()> {
        let now = Snapshot::read(store)?;
        if now == self.before {
            return Ok(());
        }
        if now.command != self.installed.command
            || (now.approval != self.before.approval && now.approval != self.installed.approval)
        {
            return Err(io::Error::other("Startup entry changed after write"));
        }
        if now.approval != self.before.approval {
            store.write_approval(self.before.approval.as_deref().ok_or_else(invalid)?)?;
        }
        // Never install a previously disabled foreign command before approval is restored.
        if now.command != self.before.command {
            if store.command()? != now.command {
                return Err(io::Error::other("Startup command changed during rollback"));
            }
            store.set_command(self.before.command.as_deref())?;
        }
        if Snapshot::read(store)? != self.before {
            return Err(io::Error::other("Startup rollback was not persisted"));
        }
        Ok(())
    }
}

pub fn query() -> io::Result<Status> {
    status(&registry::Registry, &command(&std::env::current_exe()?)?)
}
pub fn set_enabled(enabled: bool) -> io::Result<Status> {
    set(
        &registry::Registry,
        &command(&std::env::current_exe()?)?,
        enabled,
    )
}
#[cfg(test)]
#[path = "autostart_tests.rs"]
mod tests;
