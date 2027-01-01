//! Sender write-ahead records are independent of receivers; scope hashes stable host-workspace identity without storing paths/credentials.
use super::snapshot::Snapshot;
use super::{check, Error, Selection};
use crate::projection_delivery::Envelope;
use serde::Serialize;
#[path = "projection_sender_wire.rs"]
mod wire;
use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

pub const MAX_ENTRIES: usize = 64;
pub const MAX_BYTES: usize = 48 * 1024 * 1024;
pub(super) struct Prepared {
    pub(super) envelope: Envelope,
    pub(super) snapshot: Snapshot,
}
#[derive(Clone)]
pub(super) struct Record {
    pub(super) selection: Selection,
    pub(super) prepared: Arc<Prepared>,
    pub(super) cancelled: bool,
    pub(super) stop: Option<Stop>,
}
/// Only explicit stable unlink uses this; retain confirmed facts until exact canonical-metadata ACK.
#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum Stop {
    Requested,
    Unlinked,
}
otter_core::impl_json_enum! {
    for Stop {
        "requested" => Requested,
        "unlinked" => Unlinked,
    }
}
impl Serialize for Record {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Fields<'a> {
            selection: &'a Selection,
            envelope: &'a Envelope,
            snapshot: &'a Snapshot,
            // Old deny_unknown_fields readers must not resume these as live senders.
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            snapshot_only: bool,
            cancelled: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            stop: Option<Stop>,
        }
        Fields {
            selection: &self.selection,
            envelope: &self.prepared.envelope,
            snapshot: &self.prepared.snapshot,
            snapshot_only: self.prepared.envelope.snapshot_only(),
            cancelled: self.cancelled,
            stop: self.stop,
        }
        .serialize(serializer)
    }
}
#[derive(Serialize)]
pub(super) struct Document<'a> {
    version: u32,
    entries: &'a [Record],
}
impl Record {
    pub(super) fn same_intent(&self, other: &Self) -> bool {
        self.selection == other.selection && self.prepared.envelope == other.prepared.envelope
    }
}
impl<'a> Document<'a> {
    pub(super) fn new(entries: &'a [Record]) -> Self {
        Self {
            version: 1,
            entries,
        }
    }
    pub(super) fn decode(bytes: &[u8], cancel: &AtomicBool) -> Result<Vec<Record>, Error> {
        check(cancel)?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::Limit);
        }
        let wire = wire::decode(bytes)?;
        let mut keys = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let mut entries = Vec::with_capacity(wire.len());
        for value in wire {
            check(cancel)?;
            let selection = value.selection()?;
            let envelope = value.envelope()?;
            envelope
                .validate(&selection.origin)
                .map_err(|_| Error::Format)?;
            if (value.stop.is_some() && !value.cancelled)
                || value.snapshot_only != envelope.snapshot_only()
                || (value.snapshot_only && selection.target.is_none())
                || envelope.source_unit() != selection.unit
                || envelope.source_revision() != 1
                || !keys.insert(selection.clone())
                || !ids.insert((
                    envelope.origin().to_owned(),
                    envelope.projection_id().to_owned(),
                ))
            {
                return Err(Error::Format);
            }
            let snapshot = Snapshot::decode(value.snapshot, cancel)?;
            if snapshot.digest != envelope.content_digest() {
                return Err(Error::Snapshot);
            }
            entries.push(Record {
                selection,
                prepared: Arc::new(Prepared { envelope, snapshot }),
                cancelled: value.cancelled,
                stop: value.stop,
            });
        }
        check(cancel)?;
        Ok(entries)
    }
}
