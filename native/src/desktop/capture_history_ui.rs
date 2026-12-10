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
#[path = "capture_history_previews.rs"]
pub(super) mod previews;
pub(super) struct Capture {
    pub id: String,
    pub image: Image,
    pub at: u64,
    pub origin: Option<[i32; 2]>,
    pub region: Option<[i32; 4]>,
    pub monitors: Vec<[i32; 4]>,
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
    pub open: Option<Origin>,
    pub action: Option<(Origin, Action)>,
    pub captures: VecDeque<Capture>,
    pub status: Option<String>,
}
impl View {
    pub fn changed(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }
    pub fn clear_flushed_originals(&mut self, flushed: &[Arc<()>]) {
        let matches = |shot: &crate::capture_history::Screenshot| {
            shot.pending_original.is_some() && flushed.iter().any(|key| Arc::ptr_eq(key, &shot.key))
        };
        if self.data.screenshots.iter().any(matches) {
            for shot in &mut Arc::make_mut(&mut self.data).screenshots {
                if matches(shot) {
                    shot.pending_original = None;
                }
            }
        }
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
    pub fn capture_with_meta(
        &mut self,
        id: String,
        image: Image,
        origin: Option<[i32; 2]>,
        region: Option<&crate::capture_last_region::Last>,
    ) {
        if self.captures.len() >= 4 {
            self.status = Some(crate::ui_text::text("capture-history-busy").into());
            return;
        }
        let (rect, monitors) = region.map_or((None, Vec::new()), |last| {
            (Some(last.rect()), last.topology().to_vec())
        });
        self.captures.push_back(Capture {
            id,
            image,
            at: now(),
            origin: origin.or_else(|| rect.map(|r| [r[0], r[1]])),
            region: rect,
            monitors,
        });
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
    let image = {
        let canvas = state.canvas.borrow();
        canvas.capture_source().and_then(|_| canvas.image.clone())
    };
    if let Some(image) = image {
        let screen_origin = state.capture_origin.map(|p| [p.x, p.y]);
        // The original implementation deduplicates by capture unit identity; replacing the same unit repeatedly updates rather than appends.
        state.capture_history.borrow_mut().capture_with_meta(
            state.unit_id.to_string(),
            image,
            screen_origin,
            region,
        );
    }
}
pub(super) fn record_initial(state: &State, capture: bool) {
    if capture {
        if let Some(image) = state.canvas.borrow().image.clone() {
            let screen_origin = state.capture_origin.map(|p| [p.x, p.y]);
            state.capture_history.borrow_mut().capture_with_meta(
                state.unit_id.to_string(),
                image,
                screen_origin,
                None,
            );
        }
    }
}
pub(super) fn toggle(state: &State) {
    if !state.modals.blocked() && !state.session_end.paused() {
        state.capture_history.borrow_mut().toggle = Some(origin(state));
    }
}
pub(super) fn open_or_focus(state: &State) {
    if !state.modals.blocked() && !state.session_end.paused() {
        state.capture_history.borrow_mut().open = Some(origin(state));
    }
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            duration.as_millis().min(u128::from(u64::MAX)) as u64
        })
}
