//! Pre-close recycle encoding shares the single-worker lifecycle, without destroying windows, publishing source content, or staging to disk.
use super::{FrozenData, Job, Output, Purpose};
use crate::{session_library::recycle, session_write::Candidate, workspace_id::UnitId};
use std::sync::Arc;

pub struct Request {
    pub unit: UnitId,
    pub entry_id: String,
    pub created_at: String,
    pub policy: recycle::policy::Policy,
    pub now_ms: i64,
}
impl Job {
    pub fn start_recycle(
        data: FrozenData,
        request: Request,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let unit = request.unit.clone();
        let mut job = Self::start_with(notify, move |cancel| {
            let original = data.original().clone();
            let source = crate::session_document::decode(&original)
                .map_err(|error| format!("Invalid recycle source: {error:?}"))?;
            let revision = source.revision;
            // Encode the current model; old disk snapshots serve only to preserve nontarget windows and unknown fields.
            let snapshot = data
                .encode(&source, &request.unit, cancel)
                .map_err(|error| format!("Recycle snapshot: {error:?}"))?;
            let bytes = recycle::prepare(
                &original,
                recycle::Request {
                    snapshot: &snapshot,
                    unit: &request.unit,
                    entry_id: &request.entry_id,
                    created_at: &request.created_at,
                },
                request.policy,
                request.now_ms,
                cancel,
            )?;
            Ok(Output::unstaged(Candidate {
                bytes,
                expected_revision: revision,
                revision,
            }))
        })?;
        job.purpose = Purpose::Recycle(unit);
        Ok(job)
    }
}

impl Job {
    pub fn start_quick_access_recycle(
        original: crate::session_source::Source,
        space: crate::session_placement::Space,
        image: crate::desktop::image::Image,
        origin: windows::Win32::Foundation::POINT,
        request: Request,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        Self::start_library(notify, move |cancel| {
            let source = crate::session_document::decode(&original)
                .map_err(|error| format!("Invalid recycle source: {error:?}"))?;
            let revision = source.revision;
            let snapshot = super::FrozenData::encode_standalone_sticker(
                &request.unit,
                image,
                origin,
                space,
                cancel,
            )
            .map_err(|error| format!("Quick Access recycle snapshot: {error:?}"))?;
            let bytes = recycle::prepare(
                &original,
                recycle::Request {
                    snapshot: &snapshot,
                    unit: &request.unit,
                    entry_id: &request.entry_id,
                    created_at: &request.created_at,
                },
                request.policy,
                request.now_ms,
                cancel,
            )?;
            Ok(Some(Candidate {
                bytes,
                expected_revision: revision,
                revision,
            }))
        })
    }

    pub fn start_prune(
        source: crate::session_source::Source,
        policy: recycle::policy::Policy,
        now_ms: i64,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let mut job = Self::start_edit(source, super::LibraryEdit::Prune(policy, now_ms), notify)?;
        job.prune_policy = Some(policy);
        Ok(job)
    }
}
