//! The executor may spawn builds, so the one-process Art worker sandbox is not
//! its owner. Assign the whole tree to a kill-on-close job before any code runs.
use super::{Command, Duration, Result, EXIT};
use std::{
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::Child,
};
use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0},
    System::{Diagnostics::ToolHelp::*, JobObjects::*, Threading::*},
};

pub(super) struct Managed {
    pub(super) child: Child,
    job: Option<OwnedHandle>,
}

impl Managed {
    pub(super) fn spawn(command: &mut Command, valid: &dyn Fn() -> Result<()>) -> Result<Self> {
        let job = job()?;
        valid()?;
        let child = command
            .creation_flags((CREATE_NO_WINDOW | CREATE_SUSPENDED).0)
            .spawn()
            .map_err(|_| EXIT)?;
        // Establish the cleanup owner before any further fallible operation.
        let owned = Self {
            child,
            job: Some(job),
        };
        unsafe {
            AssignProcessToJobObject(
                HANDLE(owned.job.as_ref().unwrap().as_raw_handle()),
                HANDLE(owned.child.as_raw_handle()),
            )
        }
        .map_err(|_| EXIT)?;
        resume(&owned.child, valid)?;
        Ok(owned)
    }

    pub(super) fn wait_success(&mut self, timeout: Duration) -> bool {
        let result = unsafe {
            WaitForSingleObject(
                HANDLE(self.child.as_raw_handle()),
                timeout.as_millis() as u32,
            )
        };
        result == WAIT_OBJECT_0 && self.child.wait().is_ok_and(|status| status.success())
    }

    pub(super) fn shutdown(&mut self, grace: Duration) {
        let Some(job) = self.job.take() else { return };
        drop(self.child.stdin.take());
        if !grace.is_zero() {
            let _ = self.wait_success(grace);
        }
        // Also close descendants' pipe handles after an apparently clean exit.
        drop(job);
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            // Covers an error assigning the suspended child to its job.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Drop for Managed {
    fn drop(&mut self) {
        self.shutdown(Duration::ZERO);
    }
}

fn job() -> Result<OwnedHandle> {
    let info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let handle =
            OwnedHandle::from_raw_handle(CreateJobObjectW(None, None).map_err(|_| EXIT)?.0);
        SetInformationJobObject(
            HANDLE(handle.as_raw_handle()),
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32,
        )
        .map_err(|_| EXIT)?;
        Ok(handle)
    }
}

// Stable std::process keeps the primary thread handle private. The suspended
// process has one thread; verify handle ownership again after opening by ID.
fn resume(child: &Child, valid: &dyn Fn() -> Result<()>) -> Result<()> {
    unsafe {
        let snapshot = OwnedHandle::from_raw_handle(
            CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)
                .map_err(|_| EXIT)?
                .0,
        );
        let raw = HANDLE(snapshot.as_raw_handle());
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        Thread32First(raw, &mut entry).map_err(|_| EXIT)?;
        while entry.th32OwnerProcessID != child.id() {
            Thread32Next(raw, &mut entry).map_err(|_| EXIT)?;
        }
        let thread = OwnedHandle::from_raw_handle(
            OpenThread(
                THREAD_QUERY_LIMITED_INFORMATION | THREAD_SUSPEND_RESUME,
                false,
                entry.th32ThreadID,
            )
            .map_err(|_| EXIT)?
            .0,
        );
        let raw = HANDLE(thread.as_raw_handle());
        // Revocation during process creation must retire the still suspended tree.
        valid()?;
        if GetProcessIdOfThread(raw) != child.id() || ResumeThread(raw) != 1 {
            return Err(EXIT);
        }
    }
    Ok(())
}
