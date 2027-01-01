//! Release original receipt/output gates only after asynchronous JS presentation completes; neither rewrite ACK/action results nor replay commits.
use super::*;
use crate::{surface_authorized_window::PresentationError, surface_live_binding::Binding};
impl Sessions {
    #[cfg(any(test, feature = "test-support"))]
    pub fn surface_event_backlog_for_test(&self) -> usize {
        self.event_backlog()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn surface_batch_receipt_for_test(
        &self,
    ) -> Option<&crate::surface_authorized_window::BatchReceipt> {
        self.batch_receipts.last()
    }
    pub fn settle_surface_presentations(
        &mut self,
        mut finish: impl FnMut(&Binding, u64) -> Result<Option<u64>, PresentationError>,
    ) {
        for receipt in &mut self.event_receipts {
            if let Err(PresentationError::Pending(revision)) = receipt.presentation {
                receipt.presentation = finish(receipt.event.binding(), revision);
            }
        }
        for receipt in &mut self.batch_receipts {
            if let Err(PresentationError::Pending(revision)) = receipt.presentation {
                receipt.presentation = receipt
                    .events
                    .first()
                    .map_or(Err(PresentationError::Evidence), |event| {
                        finish(event.binding(), revision)
                    });
            }
        }
    }
}
