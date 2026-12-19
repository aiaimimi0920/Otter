//! Bounded authorized-window collection; confirmed terminal states may retire into independent recovery prompts.
use super::surface_authorized_window::AuthorizedWindow;
use std::{
    os::windows::io::BorrowedHandle,
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Result},
    Win32::Foundation::E_FAIL,
};
const MAX_WINDOWS: usize = 4;
#[path = "surface_failed_admission.rs"]
mod failed;
#[path = "surface_windows_images.rs"]
mod images;
#[path = "surface_windows_shutdown.rs"]
mod shutdown;
pub use failed::FailedAdmission;
pub(crate) use images::StartImageError;
#[derive(Default)]
pub struct Windows {
    entries: Vec<AuthorizedWindow>,
    failures: Vec<FailedAdmission>,
    image_cursor: usize,
    retired: Vec<crate::surface_recovery_record::Record>,
    retirement_blocked: bool,
}
impl Windows {
    pub fn status(&self) -> Option<String> {
        if let Some(failure) = self.failures.last() {
            return Some(crate::ui_text::format1(
                "integration-surface-not-open",
                "reason",
                failure.reason.as_str(),
            ));
        }
        if let Some(error) = self.entries.iter().find_map(|w| w.activation_error()) {
            return Some(crate::ui_text::format1(
                "integration-surface-action-incomplete",
                "error",
                error,
            ));
        }
        if let Some(error) = self.entries.iter().find_map(|w| w.image_error()) {
            return Some(crate::ui_text::format1(
                "integration-surface-image-incomplete",
                "error",
                error,
            ));
        }
        let shown = self.entries.iter().filter(|w| w.is_shown()).count();
        if shown > 0 {
            return Some(crate::ui_text::format1(
                "integration-surface-open-count",
                "count",
                shown,
            ));
        }
        if self.entries.iter().any(|w| w.is_alive()) {
            return Some(crate::ui_text::text("integration-surface-activating").into());
        }
        if !self.entries.is_empty()
            && self.entries.iter().all(|window| {
                window.lifecycle().is_some_and(|owner| {
                    !owner.uncertain()
                        && owner.binding().lifecycle()
                            == crate::surface_live_binding::Lifecycle::Inactive
                })
            })
        {
            return Some(crate::ui_text::text("integration-surface-inactive").into());
        }
        (!self.entries.is_empty())
            .then(|| crate::ui_text::text("integration-surface-closed-pending").into())
    }
    pub fn can_mount(&self, origin: &str, node: &str) -> bool {
        self.entries.len() + self.failures.len() < MAX_WINDOWS
            && !self
                .entries
                .iter()
                .any(|w| w.binding().origin() == origin && w.binding().node() == node)
            && !self
                .failures
                .iter()
                .any(|f| f.outcome.origin == origin && f.outcome.request.node() == node)
    }
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut AuthorizedWindow> {
        self.entries.iter_mut()
    }
    /// Retain resource requests only for current live windows/scenes; compare lifecycle and scene versions separately.
    pub(super) fn retains_resource(
        &self,
        binding: &crate::surface_live_binding::Binding,
        revision: u64,
    ) -> bool {
        self.entries.iter().any(|window| {
            window.is_alive()
                && window.binding() == binding
                && window.snapshot_revision() == revision
        })
    }
    /// Route events by exact pending event; callers must retain returned receipts after acceptance.
    pub fn accept_batch(
        &mut self,
        outcome: crate::surface_event_batch_runtime::Outcome,
        now_ms: u64,
    ) -> std::result::Result<
        super::surface_authorized_window::BatchReceipt,
        Box<crate::surface_event_batch_runtime::Outcome>,
    > {
        let mut pending = Box::new(outcome);
        for window in &mut self.entries {
            match window.accept_batch(*pending, now_ms) {
                Ok(receipt) => return Ok(receipt),
                Err(returned) => pending = returned,
            }
        }
        Err(pending)
    }
    /// Route events by exact pending event; callers must retain returned receipts after acceptance.
    pub fn accept_event(
        &mut self,
        outcome: crate::surface_event_runtime::Outcome,
        now_ms: u64,
    ) -> std::result::Result<
        super::surface_authorized_window::EventReceipt,
        Box<crate::surface_event_runtime::Outcome>,
    > {
        let mut pending = Box::new(outcome);
        for window in &mut self.entries {
            match window.accept_event(*pending, now_ms) {
                Ok(receipt) => return Ok(receipt),
                Err(returned) => pending = returned,
            }
        }
        Err(pending)
    }
    /// Return entire results on no match or identity/version rejection, retaining them in the original task collection.
    pub fn accept_activation(
        &mut self,
        outcome: crate::surface_lifecycle_runtime::Outcome,
        now_ms: u64,
        visible: bool,
    ) -> std::result::Result<(), Box<crate::surface_lifecycle_runtime::Outcome>> {
        if matches!(&outcome.result, Ok(Some(_))) {
            return Err(Box::new(outcome));
        }
        let binding = outcome.owner.binding();
        let Some(window) = self.entries.iter_mut().find(|window| {
            let expected = window.binding();
            window.lifecycle().is_none()
                && expected.origin() == binding.origin()
                && expected.instance() == binding.instance()
                && expected.attachment() == binding.attachment()
        }) else {
            let mut outcome = Box::new(outcome);
            for failure in &mut self.failures {
                match failure.accept(*outcome) {
                    Ok(()) => return Ok(()),
                    Err(returned) => outcome = returned,
                }
            }
            return Err(outcome);
        };
        let crate::surface_lifecycle_runtime::Outcome { owner, result } = outcome;
        if let Err(owner) = window.finish_activation(owner) {
            return Err(Box::new(crate::surface_lifecycle_runtime::Outcome {
                owner: *owner,
                result,
            }));
        }
        match result {
            Ok(None) => {
                let refresh = window.refresh(now_ms);
                if let Err(error) = refresh {
                    window.record_activation_error(error.to_string());
                } else if visible
                    && window.is_alive()
                    && window
                        .lifecycle()
                        .is_some_and(|owner| owner.confirmed_active())
                {
                    if let Err(error) = window.show(now_ms) {
                        window.record_activation_error(error.to_string());
                    }
                }
            }
            Ok(Some(_)) => unreachable!("recovery result is returned before owner transfer"),
            Err(error) => window.record_activation_error(crate::ui_text::format1(
                "integration-lifecycle-incomplete",
                "error",
                format!("{error:?}"),
            )),
        }
        Ok(())
    }
    /// Capacity failure returns the original owner; callers must not discard attachment-recovery evidence.
    pub fn insert(
        &mut self,
        window: AuthorizedWindow,
    ) -> std::result::Result<(), Box<AuthorizedWindow>> {
        if self.entries.len() + self.failures.len() >= MAX_WINDOWS
            || self.entries.try_reserve(1).is_err()
        {
            return Err(Box::new(window));
        }
        self.entries.push(window);
        Ok(())
    }
    /// Create windows hidden; failure records also occupy capacity, preventing unlimited error accumulation or window recreation every round.
    pub fn admit(
        &mut self,
        outcome: crate::surface_attach_runtime::Outcome,
        authorize: impl FnOnce(
            &crate::surface_attach_runtime::Outcome,
        )
            -> std::result::Result<crate::device_authorization_lease::Lease, String>,
        now_ms: u64,
    ) -> std::result::Result<(), Box<crate::surface_attach_runtime::Outcome>> {
        if self.entries.len() + self.failures.len() >= MAX_WINDOWS
            || self.entries.try_reserve(1).is_err()
            || self.failures.try_reserve(1).is_err()
        {
            return Err(Box::new(outcome));
        }
        let duplicate = outcome.binding.as_ref().is_some_and(|binding| {
            self.entries.iter().any(|window| {
                let current = window.binding();
                current.origin() == binding.origin()
                    && current.instance() == binding.instance()
                    && current.attachment() == binding.attachment()
            }) || self.failures.iter().any(|failure| {
                failure.outcome.binding.as_ref().is_some_and(|current| {
                    current.origin() == binding.origin()
                        && current.instance() == binding.instance()
                        && current.attachment() == binding.attachment()
                })
            }) || self
                .retired
                .iter()
                .any(|hint| hint.supersedes_mount(binding))
        });
        let result = if duplicate {
            Err(crate::ui_text::text("integration-attachment-retained").to_owned())
        } else if outcome.result.is_err() || outcome.uncertain || outcome.binding.is_none() {
            Err(crate::ui_text::text("integration-mount-unconfirmed").to_owned())
        } else {
            authorize(&outcome).and_then(|lease| {
                AuthorizedWindow::new(&outcome, lease, now_ms, [960, 640]).map_err(|error| {
                    crate::ui_text::format1(
                        "integration-surface-scene-rejected",
                        "error",
                        format!("{error:?}"),
                    )
                })
            })
        };
        match result {
            Ok(window) => self.entries.push(window),
            Err(reason) => self
                .failures
                .push(FailedAdmission::new(outcome, reason, duplicate)),
        }
        Ok(())
    }
    pub fn take_failure(&mut self) -> Option<FailedAdmission> {
        let index = self
            .failures
            .iter()
            .rposition(|failure| !failure.pending())?;
        Some(self.failures.remove(index))
    }
    pub(super) fn failures_mut(&mut self) -> impl Iterator<Item = &mut FailedAdmission> {
        self.failures.iter_mut()
    }
    pub fn poll(&mut self, now_ms: u64) -> Result<()> {
        let mut first = None;
        for window in &mut self.entries {
            if let Err(error) = window.refresh(now_ms) {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }
    pub fn wait_handles(&self) -> Vec<BorrowedHandle<'_>> {
        self.entries
            .iter()
            .filter(|w| w.is_alive())
            .map(|w| w.revocation_handle())
            .chain(self.javascript_wait_handles())
            .collect()
    }
    pub(crate) fn wait_budget(&self) -> usize {
        self.entries.iter().map(AuthorizedWindow::wait_budget).sum()
    }
    pub(crate) fn javascript_wait_handles(&self) -> impl Iterator<Item = BorrowedHandle<'_>> {
        self.entries
            .iter()
            .flat_map(|window| window.javascript_wait_handles())
    }
    pub fn deadline(&self, now_ms: u64) -> Result<Option<Instant>> {
        self.entries
            .iter()
            .filter(|w| w.is_alive())
            .map(|w| w.wake_at_ms())
            .min()
            .map(|expires| {
                Instant::now()
                    .checked_add(Duration::from_millis(expires.saturating_sub(now_ms)))
                    .ok_or_else(|| Error::new(E_FAIL, "Surface authorization deadline overflow"))
            })
            .transpose()
    }
    pub fn take_closed(&mut self) -> Option<AuthorizedWindow> {
        let index = self
            .entries
            .iter()
            .position(|w| !w.is_alive() && w.lifecycle().is_some() && w.javascript_finished())?;
        Some(self.entries.swap_remove(index))
    }
    /// Local exit does not impersonate remote destruction; attachment records remain for callers to harvest.
    pub fn close_all(&self) -> Result<()> {
        let mut first = None;
        for window in &self.entries {
            if let Err(error) = window.close() {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }
}
pub(super) fn now_ms() -> Result<u64> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| Error::new(E_FAIL, "Invalid authorization clock"))?;
    u64::try_from(elapsed.as_millis())
        .map_err(|_| Error::new(E_FAIL, "Authorization clock overflow"))
}
