//! Borrow old sender metadata for capacity/duplicate admission; unknown/offline associations never become native online eligibility.
use super::*;
use serde_json::value::RawValue;
use std::{borrow::Cow, collections::BTreeMap};
pub(super) struct Entries<'a>(pub Vec<&'a RawValue>);
impl<'de: 'a, 'a> serde::Deserialize<'de> for Entries<'a> {
    #[inline]
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        crate::session_document::bounded::<D, &'a RawValue, MAX_PER_UNIT>(decoder).map(Self)
    }
}
struct Legacy<'a> {
    link: LegacyLink<'a>,
    target: LegacyTarget<'a>,
}
otter_core::impl_json_object! {
    for Legacy<'a> (allow_unknown) {
        req "link" => link: LegacyLink<'a>,
        req "target" => target: LegacyTarget<'a>,
    }
}
struct LegacyLink<'a> {
    role: Cow<'a, str>,
    local_unit_id: Cow<'a, str>,
    envelope: &'a RawValue,
    revision: u64,
    digest: Cow<'a, str>,
    linked: bool,
    offline_transport: Option<Offline<'a>>,
}
otter_core::impl_json_object! {
    for LegacyLink<'a> (allow_unknown) {
        req "role" => role: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        req "localUnitId" => local_unit_id: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        req "envelope" => envelope: &'a RawValue,
        req "revision" => revision: u64,
        req "digest" => digest: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        req "linked" => linked: bool,
        def "offlineTransport" => offline_transport: Option<Offline<'a>>,
    }
}
struct Offline<'a> {
    origin: Cow<'a, str>,
}
otter_core::impl_json_object! {
    for Offline<'a> (allow_unknown) {
        req "origin" => origin: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
    }
}
struct LegacyTarget<'a> {
    device_id: Cow<'a, str>,
    name: Cow<'a, str>,
    peer_id: Option<Cow<'a, str>>,
}
otter_core::impl_json_object! {
    for LegacyTarget<'a> (allow_unknown) {
        req "deviceId" => device_id: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        req "name" => name: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        def "peerId" => peer_id: Option<Cow<'a, str>> [seed otter_core::json_obj::BorrowOptCow::new()],
    }
}
pub(super) struct Key {
    pub envelope: Envelope,
    pub origin: String,
    pub projection: String,
    pub destination: (String, String, Option<String>),
}
pub(super) fn key(raw: &str, unit: &str) -> Result<Key, Error> {
    if raw.len() > MAX_BINDING_BYTES {
        return Err(Error::Limit);
    }
    let object = fields(raw).map_err(|_| Error::Format)?;
    fields(object.get("link").ok_or(Error::Format)?.get()).map_err(|_| Error::Format)?;
    fields(object.get("target").ok_or(Error::Format)?.get()).map_err(|_| Error::Format)?;
    let value: Legacy<'_> = serde_json::from_str(raw).map_err(|_| Error::Format)?;
    let link = value.link;
    let target = value.target;
    if link.role != "source"
        || link.local_unit_id != unit
        || link.envelope.get().len() > 8192
        || !envelope::identifier(&target.device_id)
        || target.name.len() > 1024
        || target.name.chars().any(char::is_control)
        || target.peer_id.is_some() != link.offline_transport.is_some()
        || target
            .peer_id
            .as_deref()
            .is_some_and(|id| !id.strip_prefix("loom-").is_some_and(envelope::digest))
    {
        return Err(Error::Format);
    }
    let envelope: Envelope =
        serde_json::from_str(link.envelope.get()).map_err(|_| Error::Format)?;
    if envelope.validate(envelope.origin()).is_err()
        || envelope.source_unit() != unit
        || !(envelope.source_revision()..=super::super::super::envelope::MAX_REVISION)
            .contains(&link.revision)
        || !envelope::digest(&link.digest)
        || (link.revision == envelope.source_revision() && link.digest != envelope.content_digest())
    {
        return Err(Error::Format);
    }
    let origin = link
        .offline_transport
        .as_ref()
        .map(|offline| offline.origin.as_ref())
        .unwrap_or(envelope.origin());
    if envelope::canonical_origin(origin).as_deref() != Ok(origin) {
        return Err(Error::Format);
    }
    let _ = link.linked; // Old awaiting_confirmation associations may validly be false; this does not imply remote creation never occurred.
    Ok(Key {
        origin: envelope.origin().into(),
        projection: envelope.projection_id().into(),
        destination: (
            origin.into(),
            target.peer_id.as_deref().unwrap_or("").into(),
            Some(target.device_id.to_string()),
        ),
        envelope,
    })
}
pub(super) fn native(raw: &str) -> Result<bool, Error> {
    if raw.len() > MAX_BINDING_BYTES {
        return Err(Error::Limit);
    }
    let object = fields(raw).map_err(|_| Error::Format)?;
    let link = fields(object.get("link").ok_or(Error::Format)?.get()).map_err(|_| Error::Format)?;
    Ok(link.contains_key("otterNativeSend"))
}
/// Count primary source together with the array; duplicates require identical complete signed identity, not matching IDs hiding conflicts.
pub(super) fn primary(
    object: &BTreeMap<String, Cow<'_, RawValue>>,
    unit: &str,
    keys: &[Key],
) -> Result<(usize, Option<Envelope>), Error> {
    let Some(raw) = object.get("qrProjection").filter(|raw| raw.get() != "null") else {
        return Ok((0, None));
    };
    if raw.get().len() > MAX_BINDING_BYTES {
        return Err(Error::Limit);
    }
    let fields = fields(raw.get()).map_err(|_| Error::Format)?;
    let role: Cow<'_, str> = serde_json::from_str(fields.get("role").ok_or(Error::Format)?.get())
        .map_err(|_| Error::Format)?;
    if role == "receiver" {
        return Ok((0, None));
    }
    if role != "source" {
        return Err(Error::Format);
    }
    let link: LegacyLink<'_> = serde_json::from_str(raw.get()).map_err(|_| Error::Format)?;
    let envelope: Envelope =
        serde_json::from_str(link.envelope.get()).map_err(|_| Error::Format)?;
    if link.local_unit_id != unit
        || envelope.source_unit() != unit
        || envelope.validate(envelope.origin()).is_err()
        || !(envelope.source_revision()..=super::super::super::envelope::MAX_REVISION)
            .contains(&link.revision)
        || !envelope::digest(&link.digest)
        || (link.revision == envelope.source_revision() && link.digest != envelope.content_digest())
    {
        return Err(Error::Format);
    }
    let mut count = 1;
    if let Some(key) = keys
        .iter()
        .find(|key| key.origin == envelope.origin() && key.projection == envelope.projection_id())
    {
        if key.envelope != envelope {
            return Err(Error::Changed);
        }
        count = 0;
    }
    if keys.len() + count > MAX_PER_UNIT {
        return Err(Error::Limit);
    }
    Ok((count, Some(envelope)))
}
