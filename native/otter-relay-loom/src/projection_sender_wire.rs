//! Large journals borrow images/fields and reject arrays at entry 65; allocate small envelopes only after byte gates.
use super::super::snapshot::Wire as Snapshot;
use super::{Envelope, Error, Selection, MAX_ENTRIES};
use serde::{
    de::{SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::value::RawValue;
use std::{fmt, marker::PhantomData};

struct Document<'a> {
    version: u32,
    entries: Entries<'a>,
}
otter_core::impl_json_object! {
    for Document<'a> (deny_unknown) {
        req "version" => version: u32,
        req "entries" => entries: Entries<'a>,
    }
}
struct Key<'a> {
    scope: &'a str,
    origin: &'a str,
    unit: &'a str,
    target: Option<&'a str>,
    offline: Option<&'a RawValue>,
}
otter_core::impl_json_object! {
    for Key<'a> (deny_unknown) {
        req "scope" => scope: &'a str,
        req "origin" => origin: &'a str,
        req "unit" => unit: &'a str,
        def "target" => target: Option<&'a str> [with crate::projection_delivery::receive_route::some],
        def "offline" => offline: Option<&'a RawValue> [with super::super::route::present],
    }
}
pub(super) struct Record<'a> {
    selection: Key<'a>,
    envelope: &'a RawValue,
    pub(super) snapshot: Snapshot<'a>,
    pub(super) snapshot_only: bool,
    pub(super) cancelled: bool,
    pub(super) stop: Option<super::Stop>,
}
otter_core::impl_json_object! {
    for Record<'a> (deny_unknown) {
        req "selection" => selection: Key<'a>,
        req "envelope" => envelope: &'a RawValue,
        req "snapshot" => snapshot: Snapshot<'a>,
        def "snapshot_only" => snapshot_only: bool,
        req "cancelled" => cancelled: bool,
        def "stop" => stop: Option<super::Stop>,
    }
}
impl Record<'_> {
    pub(super) fn selection(&self) -> Result<Selection, Error> {
        let key = &self.selection;
        super::super::route::decode(key.offline, key.scope, key.origin, key.unit, key.target)
    }
    pub(super) fn envelope(&self) -> Result<Envelope, Error> {
        if self.envelope.get().len() > 8192 {
            return Err(Error::Limit);
        }
        serde_json::from_str(self.envelope.get()).map_err(|_| Error::Format)
    }
}
struct Entries<'a>(Vec<Record<'a>>);
impl<'de: 'a, 'a> Deserialize<'de> for Entries<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Limited<'a>(PhantomData<&'a ()>);
        impl<'de: 'a, 'a> Visitor<'de> for Limited<'a> {
            type Value = Entries<'a>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("at most 64 sender intents")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::with_capacity(MAX_ENTRIES);
                for _ in 0..MAX_ENTRIES {
                    match seq.next_element()? {
                        Some(record) => entries.push(record),
                        None => return Ok(Entries(entries)),
                    }
                }
                if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    return Err(serde::de::Error::custom("Sender journal count limit"));
                }
                Ok(Entries(entries))
            }
        }
        deserializer.deserialize_seq(Limited(PhantomData))
    }
}
pub(super) fn decode(bytes: &[u8]) -> Result<Vec<Record<'_>>, Error> {
    let document: Document<'_> = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Format)?;
    if document.version != 1 {
        return Err(Error::Format);
    }
    Ok(document.entries.0)
}
