//! Shared capability job: both message pumps may reap it; failure retains the last known catalog.
use super::{
    capability_job::{Job, Loaded, Source},
    State,
};
use windows::core::Result;
#[cfg(test)]
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, HMENU, MF_ENABLED, MF_GRAYED, MF_STRING,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, PostThreadMessageW, WM_NULL};
pub(super) const COMMAND: usize = 0x1081;
#[derive(Default)]
pub(super) struct Catalog {
    pub requested: bool,
    pub job: Job,
    pub loaded: Option<std::rc::Rc<Loaded>>,
    pub failure: Option<CatalogError>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CatalogError {
    LoomNotRunning,
    ElevatedSessionBlocked,
    ConnectionFailed,
    Timeout,
}
impl CatalogError {
    fn classify(error: super::capability_job::Error, integrations: bool) -> Self {
        use super::capability_job::Error::*;
        use crate::{loom_discovery::Error as D, loom_handshake_exchange::Error as E};
        match error {
            Discovery(D::NotFound) => Self::LoomNotRunning,
            Discovery(D::Disabled) if !integrations => Self::ElevatedSessionBlocked,
            Exchange(E::Timeout) => Self::Timeout,
            _ => Self::ConnectionFailed,
        }
    }
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::LoomNotRunning => "art-picker-no-loom",
            Self::ElevatedSessionBlocked => "art-picker-elevated",
            Self::ConnectionFailed => "art-picker-failed",
            Self::Timeout => "art-picker-timeout",
        }
    }
}
pub(super) unsafe fn request(hwnd: HWND, state: &State) -> Result<()> {
    request_for(hwnd, &state.catalog)
}
pub(super) unsafe fn request_for(hwnd: HWND, catalog: &std::cell::RefCell<Catalog>) -> Result<()> {
    let mut catalog = catalog.borrow_mut();
    if catalog.job.is_busy() || catalog.requested {
        return Ok(());
    }
    catalog.requested = true;
    if let Err(error) = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) {
        catalog.requested = false;
        return Err(error);
    }
    Ok(())
}
impl Catalog {
    fn drive(&mut self, wake: impl FnOnce() -> super::loom_execution_signal::Notify) {
        if let Some(result) = self.job.poll() {
            match result {
                Ok(loaded) => {
                    self.loaded = Some(std::rc::Rc::new(loaded));
                    self.failure = None;
                }
                Err(error) => {
                    self.failure = Some(CatalogError::classify(
                        error,
                        crate::elevation_status::allows_desktop_integrations(),
                    ))
                }
            }
        }
        if std::mem::take(&mut self.requested) && !self.job.is_busy() {
            self.failure = self
                .job
                .start(
                    Source::Discovery(crate::loom_discovery::Config::from_env()),
                    wake(),
                )
                .err()
                .map(|_| CatalogError::ConnectionFailed);
        }
    }
    pub(super) fn picker_step(&mut self, start: bool) {
        if start && !self.job.is_busy() {
            self.requested = true;
        }
        // The modal timer reaps completions. If dismissed first, wake the original UI thread.
        self.drive(|| {
            let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
            std::sync::Arc::new(move || unsafe {
                let _ = PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0));
            })
        });
    }
}
impl super::application::Application {
    pub(super) fn process_catalog(&mut self) {
        self.catalog
            .borrow_mut()
            .drive(|| self.execution_wake.callback());
        if let Err(error) = self.rebind_restored_arts() {
            eprintln!("native-session-rebind: {error}");
        }
    }
}
#[cfg(test)]
pub(super) unsafe fn append(menu: HMENU, state: &State) -> Result<()> {
    let catalog = state.catalog.borrow();
    let label = if catalog.job.is_busy() {
        crate::ui_text::text("integration-loading-capabilities").into()
    } else if catalog.failure.is_some() {
        crate::ui_text::text("integration-capabilities-load-failed").into()
    } else if let Some(loaded) = &catalog.loaded {
        crate::ui_text::format(
            "integration-capability-count",
            &[("count", loaded.handshake.arts().len().into())],
        )
    } else {
        crate::ui_text::text("integration-capabilities-not-loaded").into()
    };
    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &HSTRING::from(label))?;
    AppendMenuW(
        menu,
        MF_STRING
            | if catalog.job.is_busy() {
                MF_GRAYED
            } else {
                MF_ENABLED
            },
        COMMAND,
        &windows::core::HSTRING::from(crate::ui_text::text("integration-load-capabilities")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_distinguishes_discovery_policy_and_exchange_errors() {
        use super::super::capability_job::Error::*;
        use crate::{loom_discovery::Error as D, loom_handshake_exchange::Error as E};
        for (error, allowed, key) in [
            (Discovery(D::NotFound), true, "art-picker-no-loom"),
            (Discovery(D::Disabled), false, "art-picker-elevated"),
            (Discovery(D::Disabled), true, "art-picker-failed"),
            (Exchange(E::Closed), true, "art-picker-failed"),
            (Exchange(E::Timeout), true, "art-picker-timeout"),
        ] {
            assert_eq!(CatalogError::classify(error, allowed).key(), key);
        }
    }
    #[test]
    fn failed_menu_wakeup_rolls_back_load_request() {
        let state = State::new(None, false).unwrap();
        assert!(unsafe { request(HWND(-2isize as *mut _), &state) }.is_err());
        assert!(!state.catalog.borrow().requested);
        assert!(!state.catalog.borrow().job.is_busy());
        assert!(super::super::group_lock::allows(COMMAND));
    }
}
