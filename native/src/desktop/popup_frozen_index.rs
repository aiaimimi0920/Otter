//! Frozen-library menu-index worker: read immutable original text, emit bounded text, and neither decode images nor authorize files.
use super::worker::{self, Slot};
use crate::{
    desktop::loom_execution_signal::Notify,
    session_library::{self, Kind},
    session_source::Source,
};
use otter_core::library_search_filter::{IndexText, Snippet};
use std::sync::atomic::Ordering;
pub(in crate::desktop) struct Entry {
    pub id: String,
    pub label: String,
    pub source_unit: String,
    pub keywords: IndexText,
}
pub(in crate::desktop) type Index = [Result<Vec<Entry>, String>; 2];

/// All viewports use display slots; only this boundary knows the on-disk FIFO order.
pub(super) fn displayed<T>(items: &[T], kind: Kind, slot: usize) -> Option<&T> {
    match kind {
        Kind::RecycleBin => items.iter().rev().nth(slot),
        Kind::ReferenceLibrary => items.get(slot),
    }
}
pub(in crate::desktop) struct Job(worker::Job<Index>);
impl Job {
    pub fn start(
        slot: &Slot<Index>,
        source: Source,
        notify: Option<Notify>,
    ) -> std::io::Result<Option<Self>> {
        slot.start("otter-frozen-menu", notify, move |signal| {
            [Kind::RecycleBin, Kind::ReferenceLibrary].map(|kind| {
                if signal.load(Ordering::Acquire) {
                    return Err("Cancelled".into());
                }
                let library = session_library::decode(&source, kind)?;
                let mut entries = Vec::with_capacity(library.entries().len());
                for slot in 0..library.entries().len() {
                    let entry = displayed(library.entries(), kind, slot).unwrap();
                    if signal.load(Ordering::Acquire) {
                        return Err("Cancelled".into());
                    }
                    let date: String = entry
                        .created_at
                        .chars()
                        .take(48)
                        .map(|ch| if ch.is_control() { ' ' } else { ch })
                        .collect();
                    let label = format!(
                        "{} × {} · {}",
                        entry.window.w,
                        entry.window.h,
                        date.replace('&', "&&")
                    );
                    entries.push(Entry {
                        keywords: IndexText::favorite(
                            &label,
                            &entry.entry_id,
                            &entry.source_sticker_id,
                            keywords(entry).as_str(),
                        ),
                        id: entry.entry_id.to_string(),
                        source_unit: entry.source_sticker_id.to_string(),
                        label,
                    });
                }
                Ok(entries)
            })
        })
        .map(|job| job.map(Self))
    }
    pub fn deadline(&self) -> Option<std::time::Instant> {
        self.0.deadline()
    }
    pub fn poll(&mut self) -> Option<Index> {
        Some(
            self.0
                .poll()?
                .unwrap_or_else(|_| [Err("Worker failed".into()), Err("Worker failed".into())]),
        )
    }
}

fn keywords(entry: &crate::session_library::Entry<'_>) -> Snippet {
    // Inspect only already saved metadata on the index worker. Skip oversized
    // optional attachments; never deserialize or decode a snapshot's image URLs.
    let window = &entry.window;
    let legacy = crate::sticker_extra_text::Legacy::restore(
        window.ocr_result.filter(|v| v.get().len() <= 65536),
        None,
    );
    let store = crate::unit_attachment_store::Store::restore(
        window.extension_state.filter(|v| v.get().len() <= 65536),
    );
    let ocr = crate::sticker_extra_text::text(
        crate::sticker_extra_text::Kind::Ocr,
        &store,
        None,
        &legacy,
    );
    let mut words = Snippet::from_saved(ocr.as_deref());
    struct Notes {
        name: Option<String>,
        note: Option<String>,
        source_app: Option<String>,
        window_title: Option<String>,
    }
    otter_core::impl_json_object! {
        for Notes (allow_unknown) {
            def "name" => name: Option<String>,
            def "note" => note: Option<String>,
            def "sourceApp" => source_app: Option<String>,
            def "windowTitle" => window_title: Option<String>,
        }
    }
    for raw in [window.params, window.capture_meta]
        .into_iter()
        .flatten()
        .filter(|v| v.get().len() <= 8192)
    {
        if let Ok(n) = serde_json::from_str::<Notes>(raw.get()) {
            for s in [n.name, n.note, n.source_app, n.window_title]
                .into_iter()
                .flatten()
            {
                words.add_label(&s);
            }
        }
    }
    words
}
