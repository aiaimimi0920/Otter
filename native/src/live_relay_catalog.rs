//! Authenticated session-selection catalog: complete validation, disambiguation, and bounded output without credentials/observed business snapshots.
use super::*;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    pub identity: Identity,
    pub revision: u64,
    pub member: bool,
    pub direct_view: bool,
}
struct Catalog {
    protocol_version: String,
    sessions: Vec<Box<serde_json::value::RawValue>>,
}
otter_core::impl_json_object! {
    for Catalog (allow_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "sessions" => sessions: Vec<Box<serde_json::value::RawValue>>,
    }
}
struct Header {
    session: SessionHeader,
    direct_view: bool,
}
otter_core::impl_json_object! {
    for Header (allow_unknown) {
        req "session" => session: SessionHeader,
        def "directView" => direct_view: bool,
    }
}
struct SessionHeader {
    session_id: String,
}
otter_core::impl_json_object! {
    for SessionHeader (allow_unknown) {
        req "sessionId" => session_id: String,
    }
}
impl Control<'_> {
    /// Lists provide selection candidates only; joining must recheck source/epoch by identity, not treat listing as join authorization.
    pub fn catalog(&self) -> Result<Vec<CatalogEntry>, Error> {
        let bytes = self.send("GET", "/v1/live/sessions", &[], Duration::from_secs(10))?;
        parse(&bytes, self.session.device_id())
    }
}
fn parse(bytes: &[u8], device: &str) -> Result<Vec<CatalogEntry>, Error> {
    let catalog: Catalog = protocol::parse(bytes).map_err(Error::Protocol)?;
    if catalog.protocol_version != protocol::PROTOCOL || catalog.sessions.len() > 512 {
        return Err(Error::Discovery);
    }
    let mut entries = Vec::with_capacity(catalog.sessions.len());
    let mut ids = std::collections::HashSet::new();
    for raw in catalog.sessions {
        let header: Header = serde_json::from_str(raw.get()).map_err(|_| Error::Discovery)?;
        path(&header.session.session_id, None)?;
        if !ids.insert(header.session.session_id.clone()) {
            return Err(Error::Discovery);
        }
        let snapshot = Snapshot::parse(raw.get().as_bytes(), &header.session.session_id)
            .map_err(Error::Protocol)?;
        entries.push(CatalogEntry {
            member: snapshot.renewal(snapshot.identity(), device).is_ok(),
            revision: snapshot.revision(),
            direct_view: header.direct_view,
            identity: snapshot.identity().clone(),
        });
    }
    let mut keys: Vec<(u64, &str, usize)> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (0, e.identity.session(), i))
        .collect();
    otter_core::sort::by_u64_str(&mut keys);
    let mut order: Vec<usize> = keys.into_iter().map(|(_, _, i)| i).collect();
    otter_core::sort::apply_permutation(&mut entries, &mut order);
    Ok(entries)
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "live_relay_catalog_tests.rs"]
mod tests;
