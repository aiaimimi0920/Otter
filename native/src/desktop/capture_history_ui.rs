//! UI-thread shared history snapshots and bounded intents; callbacks do no disk I/O, window creation, or thread startup.
use super::State;
use crate::{
    capture_history::Data, image_decode::Image, stroke_style::Color, workspace_id::UnitId,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    sync::Arc,
};
pub(in crate::desktop) const COMMAND: usize = 0x2320;
pub(super) type Shared = Rc<RefCell<View>>;
#[path = "capture_history_library.rs"]
mod library;
pub(super) use library::Page;
// A burst of shared dock images must neither starve ordinary pins nor bypass the
// history worker's backpressure. Both lanes consume the same FIFO and pixel budget.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum CaptureLane {
    Ordinary,
    QuickAccess,
}
#[path = "capture_history_previews.rs"]
pub(super) mod previews;
pub(super) struct Capture {
    lane: CaptureLane,
    pub key: Arc<()>,
    pub id: String,
    pub image: Image,
    pub at: u64,
    pub origin: Option<[i32; 2]>,
    pub region: Option<[i32; 4]>,
    pub monitors: Vec<[i32; 4]>,
    pub source_app: Option<String>,
}
pub(super) struct VectorSync {
    pub key: Arc<()>,
    pub editor: crate::editor::Editor,
    pub local_text: Option<super::translation_overrides::Table>,
    pub ocr_text: Option<String>,
}
#[derive(Clone)]
pub(super) struct Origin {
    pub unit: UnitId,
    pub lifetime: Rc<Cell<bool>>,
}
#[derive(Clone)]
pub(super) enum Action {
    Color(Color, String),
    Reuse(Arc<()>, Image),
    ReuseBatch(Vec<(Arc<()>, Image)>),
    ReuseBatchUnavailable,
    Delete(Arc<()>),
    Frozen(Vec<super::frozen_library_ui::Choice>),
    Recapture(crate::capture_last_region::Last),
}
#[derive(Default)]
pub(super) struct View {
    pub profile_root: Option<std::path::PathBuf>,
    pub last_region: Option<crate::capture_last_region::Last>,
    pub recent_regions: crate::capture_last_region::RecentRegions,
    // Window actions and the save worker keep the exact revision they observed.
    pub data: Arc<Data>,
    pub revision: u64,
    pub previews: previews::Previews,
    pub toggle: Option<Origin>,
    pub open: Option<(Origin, Page)>,
    pub action: Option<(Origin, Action)>,
    pub captures: VecDeque<Capture>,
    pub encoding: Option<Arc<()>>,
    pub syncing: Option<Arc<()>>,
    pub cleared: bool,
    pub vector_syncs: VecDeque<VectorSync>,
    pub status: Option<String>,
}
impl View {
    pub fn changed(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }
    pub fn clear_flushed(&mut self, flushed: &crate::capture_history::store::Flushed) {
        let match_orig = |shot: &crate::capture_history::Screenshot| {
            shot.pending_original.is_some()
                && flushed.originals.iter().any(|k| Arc::ptr_eq(k, &shot.key))
        };
        let match_vec = |shot: &crate::capture_history::Screenshot| {
            shot.pending_vectors.is_some()
                && flushed.vectors.iter().any(|k| Arc::ptr_eq(k, &shot.key))
        };
        if self
            .data
            .screenshots
            .iter()
            .any(|shot| match_orig(shot) || match_vec(shot))
        {
            for shot in &mut Arc::make_mut(&mut self.data).screenshots {
                if match_orig(shot) {
                    shot.pending_original = None;
                }
                if match_vec(shot) {
                    shot.pending_vectors = None;
                }
            }
        }
    }
    pub fn apply_ocr(&mut self, key: &Arc<()>, text: String) {
        let Some(text) = crate::capture_history::normalize_ocr_snippet(&text) else {
            return;
        };
        let Some(index) = self
            .data
            .screenshots
            .iter()
            .position(|shot| Arc::ptr_eq(&shot.key, key) && shot.ocr_text.is_none())
        else {
            return;
        };
        Arc::make_mut(&mut self.data).screenshots[index].ocr_text = Some(text);
        self.changed();
    }
    pub fn apply_vectors(
        &mut self,
        key: &Arc<()>,
        digest: Option<String>,
        pending: Option<crate::pixels::Pixels>,
        ocr_text: Option<String>,
    ) {
        let ocr = ocr_text
            .as_deref()
            .and_then(crate::capture_history::normalize_ocr_snippet);
        let Some(index) = self
            .data
            .screenshots
            .iter()
            .position(|shot| Arc::ptr_eq(&shot.key, key))
        else {
            return;
        };
        let shot = &self.data.screenshots[index];
        let ocr_update = shot.ocr_text.is_none() && ocr.is_some();
        let vec_update =
            shot.vector_digest != digest || (digest.is_none() && shot.pending_vectors.is_some());
        if !vec_update && !ocr_update {
            return;
        }
        let target = &mut Arc::make_mut(&mut self.data).screenshots[index];
        if vec_update {
            target.vector_digest = digest;
            target.pending_vectors = pending;
        }
        if ocr_update {
            target.ocr_text = ocr;
        }
        self.changed();
    }
    pub fn enqueue_vector_sync(&mut self, sync: VectorSync) {
        // At most one snapshot per live row, plus bounded pending captures. A stale
        // row can no longer consume a slot or evict another pin's last edit.
        self.vector_syncs.retain(|item| {
            !Arc::ptr_eq(&item.key, &sync.key)
                && (self.data.by_key(&item.key).is_some()
                    || self
                        .encoding
                        .as_ref()
                        .is_some_and(|k| Arc::ptr_eq(k, &item.key))
                    || self.captures.iter().any(|c| Arc::ptr_eq(&c.key, &item.key)))
        });
        self.vector_syncs.push_back(sync);
    }
    pub fn record_region(&mut self, last: crate::capture_last_region::Last) {
        self.last_region = Some(last.clone());
        self.recent_regions.push(last);
    }
    pub fn recent_regions_snapshot(&self) -> crate::capture_last_region::RecentRegions {
        if self.recent_regions.is_empty() {
            crate::capture_last_region::RecentRegions::from_single(self.last_region.clone())
        } else {
            self.recent_regions.clone()
        }
    }
    pub fn color(&mut self, color: Color) {
        Arc::make_mut(&mut self.data).color(color, now());
        self.changed();
    }
    pub fn screenshot(&mut self, mut entry: crate::capture_history::Screenshot) {
        self.previews.captured(&mut entry);
        Arc::make_mut(&mut self.data).screenshot(entry);
        self.previews.retain_current(&self.data);
        self.changed();
    }
    pub fn clear_screenshots(&mut self) {
        self.cleared = true;
        self.captures.clear();
        self.encoding = None;
        self.syncing = None;
        Arc::make_mut(&mut self.data).screenshots.clear();
        self.vector_syncs.clear();
        self.previews.retain_current(&self.data);
        self.changed();
    }
    pub fn remove_screenshot(&mut self, id: &str) {
        if Arc::make_mut(&mut self.data).remove(id) {
            self.previews.retain_current(&self.data);
            self.changed();
        }
    }
    #[cfg(test)]
    pub fn capture(&mut self, id: String, image: Image) {
        self.capture_with_meta(id, image, None, None);
    }
    #[cfg(test)]
    pub fn capture_with_meta(
        &mut self,
        id: String,
        image: Image,
        origin: Option<[i32; 2]>,
        region: Option<&crate::capture_last_region::Last>,
    ) {
        self.capture_with_source(CaptureLane::Ordinary, id, image, origin, region, None);
    }
    pub fn has_capacity(&self, lane: CaptureLane) -> bool {
        let limit = match lane {
            CaptureLane::Ordinary => 4,
            CaptureLane::QuickAccess => usize::from(otter_core::wave3_prefs::MAX_MAX_COUNT),
        };
        self.captures.iter().filter(|c| c.lane == lane).count() < limit
    }
    pub fn capture_with_source(
        &mut self,
        lane: CaptureLane,
        id: String,
        image: Image,
        origin: Option<[i32; 2]>,
        region: Option<&crate::capture_last_region::Last>,
        source_app: Option<String>,
    ) -> Option<Arc<()>> {
        if !self.has_capacity(lane) {
            self.status = Some(crate::ui_text::text("capture-history-busy").into());
            return None;
        }
        let (rect, monitors) = region.map_or((None, Vec::new()), |last| {
            (Some(last.rect()), last.topology().to_vec())
        });
        let key = Arc::new(());
        self.captures.push_back(Capture {
            lane,
            key: key.clone(),
            id,
            image,
            at: now(),
            origin: origin.or_else(|| rect.map(|r| [r[0], r[1]])),
            region: rect,
            monitors,
            source_app,
        });
        Some(key)
    }
}
pub(super) fn origin(state: &State) -> Origin {
    Origin {
        unit: state.unit_id.clone(),
        lifetime: state.file_dialog.clone(),
    }
}
#[cfg(test)]
pub(super) fn record(state: &State) {
    record_with_region(state, None);
}
pub(super) fn record_with_region(state: &State, region: Option<&crate::capture_last_region::Last>) {
    let (image, source_app) = {
        let canvas = state.canvas.borrow();
        let image = canvas.capture_source().and_then(|_| canvas.image.clone());
        let app = canvas
            .source_naming()
            .and_then(|meta| crate::capture_history::normalize_source_app(&meta.app));
        (image, app)
    };
    if let Some(image) = image {
        let screen_origin = state.capture_origin.map(|p| [p.x, p.y]);
        // The original implementation deduplicates by capture unit identity; replacing the same unit repeatedly updates rather than appends.
        state.history_synced_revision.set(None);
        *state.history_key.borrow_mut() = state.capture_history.borrow_mut().capture_with_source(
            CaptureLane::Ordinary,
            state.unit_id.to_string(),
            image,
            screen_origin,
            region,
            source_app,
        );
    }
}
pub(super) fn record_initial(state: &State, capture: bool) {
    if capture {
        let (image, source_app) = {
            let canvas = state.canvas.borrow();
            let app = canvas
                .source_naming()
                .and_then(|meta| crate::capture_history::normalize_source_app(&meta.app));
            (canvas.image.clone(), app)
        };
        if let Some(image) = image {
            let screen_origin = state.capture_origin.map(|p| [p.x, p.y]);
            state.history_synced_revision.set(None);
            *state.history_key.borrow_mut() =
                state.capture_history.borrow_mut().capture_with_source(
                    CaptureLane::Ordinary,
                    state.unit_id.to_string(),
                    image,
                    screen_origin,
                    None,
                    source_app,
                );
        }
    }
}
fn cached_ocr_text(state: &State, editor: &crate::editor::Editor) -> Option<String> {
    let payload = super::local_ocr_job::cached_payload_for(state, editor)?;
    let raw = payload.get("fullText")?.as_str()?;
    crate::capture_history::normalize_ocr_snippet(raw)
}
pub(super) fn sync_annotations(state: &State) {
    if state.live_pin.get() || state.is_art() || state.anim_active.get() {
        return;
    }
    let Some(key) = state.history_key.borrow().clone() else {
        return;
    };
    let (revision, editor, ocr_text, had_vectors) = {
        let canvas = state.canvas.borrow();
        let Some(image) = canvas.image.as_ref() else {
            return;
        };
        let revision = canvas.editor.revision();
        if state.history_synced_revision.get() == Some(revision) {
            return;
        }
        if canvas.editor.crop_view().is_some()
            || canvas.editor.raster_base_projection().is_some()
            || canvas.editor.mirror_state() != crate::editor::MirrorState::default()
            || canvas
                .editor
                .layers()
                .is_some_and(|layers| layers.annotations.is_some())
        {
            return;
        }
        let (matched, had_vectors) = {
            let view = state.capture_history.borrow();
            let shot = view.data.by_key(&key);
            let matches = shot.is_some_and(|s| s.width == image.width && s.height == image.height)
                || view.encoding.as_ref().is_some_and(|k| Arc::ptr_eq(k, &key))
                || view.captures.iter().any(|c| Arc::ptr_eq(&c.key, &key));
            let pending = view.syncing.as_ref().is_some_and(|k| Arc::ptr_eq(k, &key))
                || view.vector_syncs.iter().any(|v| Arc::ptr_eq(&v.key, &key));
            (
                matches,
                pending || shot.is_some_and(|s| s.vector_digest.is_some()),
            )
        };
        if !matched {
            return;
        }
        let Ok(snapshot) = canvas.editor.duplicate_snapshot() else {
            return;
        };
        let ocr = cached_ocr_text(state, &canvas.editor);
        (revision, snapshot, ocr, had_vectors)
    };
    state.history_synced_revision.set(Some(revision));
    super::extension_document::observe(state);
    let local_text = state
        .extension_document
        .borrow()
        .translations
        .history_edits();
    let has_vectors =
        local_text.is_some() || crate::capture_history::vectors::has_persisted_vectors(&editor);
    if !has_vectors && !had_vectors {
        if let Some(text) = ocr_text {
            state.capture_history.borrow_mut().apply_ocr(&key, text);
        }
        return;
    }
    state
        .capture_history
        .borrow_mut()
        .enqueue_vector_sync(VectorSync {
            key,
            editor,
            local_text,
            ocr_text,
        });
}
pub(super) fn toggle(state: &State) {
    if !state.modals.blocked() && !state.session_end.paused() {
        sync_annotations(state);
        state.capture_history.borrow_mut().toggle = Some(origin(state));
    }
}
pub(super) fn open_or_focus(state: &State) {
    open_library(state, Page::History);
}
pub(super) fn open_library(state: &State, page: Page) {
    if !state.modals.blocked() && !state.session_end.paused() {
        if page == Page::History {
            sync_annotations(state);
        }
        state.capture_history.borrow_mut().open = Some((origin(state), page));
    }
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().min(u128::from(u64::MAX)) as u64
        })
}
