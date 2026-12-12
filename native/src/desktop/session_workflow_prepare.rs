//! Restored candidates to actual workflow snapshots: chain parameter policy and native baking; encoding leases outlive snapshots.
use super::*;
use crate::session_document::workflow_snapshot::{self, content, Snapshot};
#[path = "session_workflow_job.rs"]
pub mod job;

pub struct Prepared {
    // Field-release order is contractual: release the Data URL-containing snapshot before its budget lease.
    snapshot: Snapshot,
    _leases: Vec<crate::byte_budget::Lease>,
}
impl Prepared {
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
}
impl VectorCandidate {
    /// Worker-thread call; candidates come from saved versions, but this method proves neither persistence nor authorization and sends no network requests.
    pub fn prepare_workflow_snapshot(
        &self,
        catalog: &[serde_json::Value],
        cancel: &AtomicBool,
    ) -> Result<Prepared> {
        self.prepare_workflow_snapshot_with_root(catalog, None, cancel)
    }
    pub fn prepare_workflow_snapshot_with_root(
        &self,
        catalog: &[serde_json::Value],
        root: Option<&crate::desktop::session_asset_root::Root>,
        cancel: &AtomicBool,
    ) -> Result<Prepared> {
        let document = self.candidate.decode_retained(cancel)?;
        self.prepare_workflow_snapshot_from(&document, catalog, root, cancel)
    }

    fn prepare_workflow_snapshot_from(
        &self,
        document: &session_document::Document<'_>,
        catalog: &[serde_json::Value],
        root: Option<&crate::desktop::session_asset_root::Root>,
        cancel: &AtomicBool,
    ) -> Result<Prepared> {
        check(cancel)?;
        if self.vectors.len() != self.candidate.placements.len()
            || self.vectors.iter().any(|(_, restored)| {
                restored.editor.revision() != 0 || restored.editor.draft().is_some()
            })
        {
            return Err(Error::new(
                E_ABORT,
                "Workflow candidate changed after restoration",
            ));
        }
        let mut leases = Vec::new();
        leases
            .try_reserve_exact(self.vectors.len())
            .map_err(|_| Error::new(E_INVALIDARG, "Cannot reserve workflow image ownership"))?;
        let snapshot = workflow_snapshot::sources::with_document_sources(
            document,
            catalog,
            cancel,
            |sources| {
                content::prepare_from(
                    document,
                    self.candidate.revision,
                    catalog,
                    cancel,
                    |index, window, _, _| {
                        let images = self
                            .candidate
                            .images
                            .get(index)
                            .filter(|images| images.unit.as_str() == window.id)
                            .ok_or(workflow_snapshot::Error::Node)?;
                        let existing = if window.otter_native_pin_layers.is_some() {
                            // Never substitute a graph input or a pre-edit image
                            // for a layered pin, including a completely hidden stack.
                            Some(
                                images
                                    .source
                                    .as_ref()
                                    .ok_or(workflow_snapshot::Error::Content)?,
                            )
                        } else if sources[index].is_some()
                            && window.src.as_deref() == sources[index]
                        {
                            images.source.as_ref()
                        } else if sources[index].is_some()
                            && window.preview_src.as_deref() == sources[index]
                        {
                            images.preview.as_ref()
                        } else {
                            None
                        };
                        let loaded;
                        let selected = match existing {
                            Some(image) => image,
                            None => {
                                let reference =
                                    sources[index].ok_or(workflow_snapshot::Error::Content)?;
                                loaded = crate::desktop::session_prepare::workflow_image(
                                    window, reference, root, cancel,
                                )
                                .map_err(|_| {
                                    if cancel.load(Ordering::Acquire) {
                                        workflow_snapshot::Error::Cancelled
                                    } else {
                                        workflow_snapshot::Error::Content
                                    }
                                })?;
                                &loaded
                            }
                        };
                        let png = self
                            .bake_window_image_png(index, window, Some(selected), cancel)
                            .map_err(|_| {
                                if cancel.load(Ordering::Acquire) {
                                    workflow_snapshot::Error::Cancelled
                                } else {
                                    workflow_snapshot::Error::Content
                                }
                            })?;
                        let encoded = crate::loom_base64::encode_png_data_url(&png, cancel)
                            .map_err(|error| {
                                if error == crate::loom_base64::Error::Cancelled {
                                    workflow_snapshot::Error::Cancelled
                                } else {
                                    workflow_snapshot::Error::Budget
                                }
                            })?;
                        let (text, lease) = encoded.into_parts();
                        leases.push(lease);
                        Ok(text)
                    },
                )
            },
        )
        .map_err(|error| {
            Error::new(
                if error == workflow_snapshot::Error::Cancelled {
                    E_ABORT
                } else {
                    E_INVALIDARG
                },
                format!("Workflow content preparation failed: {error:?}"),
            )
        })?;
        check(cancel)?;
        Ok(Prepared {
            snapshot,
            _leases: leases,
        })
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_workflow_source_pixels_tests.rs"]
mod source_pixels_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_workflow_prepare_tests.rs"]
mod tests;
