//! Modeless recycle/favorites adapter for the history grid. Rows, selection keys
//! and decoded thumbnails all belong to one immutable session snapshot.
use super::*;
use crate::{
    desktop::{
        frozen_library_ui::{self, Choice},
        open_job::MAX_BATCH,
        popup_frozen_worker as worker,
        popup_menu::{
            frozen::{index, preview},
            Workers,
        },
    },
    session_library::Kind,
    session_source::Source,
};
use std::{rc::Rc, time::Instant};
use windows::core::Error;

#[derive(Default)]
pub(super) struct Rows {
    pub entries: Vec<index::Entry>,
    pub keys: Vec<Arc<()>>,
    pub thumbs: preview::Cards,
    source: Option<Source>,
    loading: bool,
    failed: bool,
    busy: bool,
}
impl Rows {
    pub fn slot(&self, key: &Arc<()>) -> Option<usize> {
        self.keys.iter().position(|k| Arc::ptr_eq(k, key))
    }
    fn matches(&self, next: Option<&Source>) -> bool {
        match (self.source.as_ref(), next) {
            (Some(old), Some(new)) => old.same_storage(new),
            (None, None) => true,
            _ => false,
        }
    }
}

#[derive(Default)]
struct Jobs {
    index: Option<index::Job>,
    cards: Option<worker::Job<preview::Cards>>,
    requested: Vec<usize>,
}

pub(super) struct View {
    pub page: Page,
    pub rows: RefCell<Rows>,
    kind: Kind,
    shared: Rc<RefCell<frozen_library_ui::View>>,
    workers: Workers,
    jobs: RefCell<Jobs>,
}

impl View {
    pub fn new(page: Page, shared: Rc<RefCell<frozen_library_ui::View>>) -> Self {
        let kind = match page {
            Page::Recycle => Kind::RecycleBin,
            Page::Favorites => Kind::ReferenceLibrary,
            Page::History => unreachable!("history owns its own previews"),
        };
        let workers = shared.borrow().workers.clone();
        Self {
            page,
            kind,
            shared,
            workers,
            jobs: Default::default(),
            rows: Default::default(),
        }
    }
    pub fn deadline(&self) -> Option<Instant> {
        let jobs = self.jobs.borrow();
        jobs.index
            .as_ref()
            .and_then(index::Job::deadline)
            .into_iter()
            .chain(jobs.cards.as_ref().and_then(worker::Job::deadline))
            .min()
    }
    pub fn empty(&self, filtered: bool) -> &'static str {
        let rows = self.rows.borrow();
        if rows.loading {
            "library-loading"
        } else if rows.failed {
            "library-unavailable-data-preserved"
        } else {
            self.page.empty(filtered)
        }
    }
    pub fn ready(&self, keys: &[Arc<()>]) -> bool {
        let rows = self.rows.borrow();
        !rows.busy
            && (1..=MAX_BATCH).contains(&keys.len())
            && keys.iter().all(|key| rows.slot(key).is_some())
    }
    pub fn action(&self, keys: &[Arc<()>], remove: bool) -> Option<Action> {
        if !self.ready(keys) {
            return None;
        }
        let rows = self.rows.borrow();
        let source = rows.source.as_ref()?;
        let choices = keys
            .iter()
            .map(|key| {
                Some(Choice {
                    source: source.clone(),
                    kind: self.kind,
                    remove,
                    entry_id: rows.entries.get(rows.slot(key)?)?.id.clone(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Action::Frozen(choices))
    }
    fn poll_index(&self) -> Result<(bool, bool)> {
        let shared = self.shared.borrow();
        let mut rows = self.rows.borrow_mut();
        let mut jobs = self.jobs.borrow_mut();
        let mut changed = !rows.matches(shared.source.as_ref());
        if changed {
            // Dropping a Job cancels it; the application owns its retired slot
            // until the thread exits. Never join on this HWND's event path.
            *jobs = Jobs::default();
            *rows = Rows {
                source: shared.source.clone(),
                loading: shared.source.is_some(),
                ..Default::default()
            };
        }
        let busy = shared.busy || shared.request.is_some() || !shared.batch.is_empty();
        let redraw = busy != rows.busy;
        rows.busy = busy;
        if rows.loading {
            if let Some(source) = rows.source.as_ref().filter(|_| jobs.index.is_none()) {
                jobs.index = index::Job::start(
                    &self.workers.window_index,
                    source.clone(),
                    self.workers.notify.clone(),
                )
                .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
            }
            if let Some([recycle, favorites]) = jobs.index.as_mut().and_then(index::Job::poll) {
                jobs.index = None;
                rows.loading = false;
                changed = true;
                let result = match self.kind {
                    Kind::RecycleBin => recycle,
                    Kind::ReferenceLibrary => favorites,
                };
                match result {
                    Ok(entries) => {
                        rows.keys = entries.iter().map(|_| Arc::new(())).collect();
                        rows.entries = entries;
                    }
                    Err(_) => rows.failed = true,
                }
            }
        }
        Ok((changed, redraw))
    }

    fn poll_cards(&self, state: &State, metrics: &layout::Metrics) -> Result<bool> {
        let mut rows = self.rows.borrow_mut();
        let mut jobs = self.jobs.borrow_mut();
        let mut redraw = false;
        if let Some(result) = jobs.cards.as_mut().and_then(worker::Job::poll) {
            rows.thumbs = result.map_err(|_| Error::from(E_FAIL))?;
            jobs.cards = None;
            redraw = true;
        }
        if jobs.cards.is_some() || rows.entries.is_empty() {
            return Ok(redraw);
        }
        let filter = state.filter.borrow();
        let slots = &filter.shots;
        let range = metrics.visible_shot_rows(slots.len(), state.scroll.get());
        let width = metrics.columns as usize;
        let visible =
            &slots[(range.start * width).min(slots.len())..(range.end * width).min(slots.len())];
        if visible == jobs.requested || visible.is_empty() {
            return Ok(redraw);
        }
        let Some(source) = rows.source.clone() else {
            return Ok(redraw);
        };
        let kind = self.kind;
        let ids = visible.to_vec();
        jobs.cards = self
            .workers
            .window_cards
            .start(
                "otter-library-cards",
                self.workers.notify.clone(),
                move |stop| preview::cards(&source, kind, ids, stop),
            )
            .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
        if jobs.cards.is_some() {
            jobs.requested = visible.to_vec();
        }
        Ok(redraw)
    }
    pub unsafe fn update(&self, hwnd: HWND, state: &State) -> Result<()> {
        let (changed, redraw) = self.poll_index()?;
        if changed {
            search::refresh(hwnd, state);
            grid_nav::reconcile(state);
            layout::clamp_and_invalidate(hwnd, state)?;
        }
        if self.poll_cards(state, &layout::Metrics::compute(hwnd, state)?)? || redraw {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        Ok(())
    }
}
