//! Background generation of bounded collaborative inclusion evidence; no raster/Document copies or claims of committed disk state.
use super::{
    journal::Context,
    workspace::{Role, Snapshot},
    Document, Route,
};
use sha2::{Digest, Sha256};

pub(crate) struct Index(Vec<Entry>);
struct Entry {
    context: Context,
    projection: String,
    route: Route,
    role: Role,
    document: [u8; 32],
}
impl Index {
    pub(crate) fn capture(source: &crate::session_document::Document<'_>) -> Option<Self> {
        let mut entries = Vec::new();
        for window in &source.windows {
            let Some(snapshot) = Snapshot::restore(window, source.projection_scope).ok()? else {
                continue;
            };
            if entries.len() >= super::workspace::MAX_ENTRIES {
                return None;
            }
            if snapshot.suspended().is_none() {
                entries.push(Entry {
                    context: snapshot.context().clone(),
                    projection: snapshot.projection_id().into(),
                    route: snapshot.route(),
                    role: snapshot.role(),
                    document: digest(snapshot.document())?,
                });
            }
        }
        Some(Self(entries))
    }
    pub(crate) fn includes(&self, snapshot: &Snapshot) -> bool {
        snapshot.suspended().is_none()
            && digest(snapshot.document()).is_some_and(|document| {
                self.0.iter().any(|entry| {
                    entry.context == *snapshot.context()
                        && entry.projection == snapshot.projection_id()
                        && entry.route == snapshot.route()
                        && entry.role == snapshot.role()
                        && entry.document == document
                })
            })
    }
}
fn digest(document: &Document) -> Option<[u8; 32]> {
    let mut hash = Sha256::new();
    crate::json_utf8::to_dyn_writer(&mut hash, document).ok()?;
    Some(hash.finalize().into())
}
