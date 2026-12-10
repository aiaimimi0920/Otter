//! One cancellable translation bake per pin, with the shared edit-worker and pixel budgets.
use super::{
    extension_document::{Source, Stamp},
    image::Image,
    popup_frozen_worker::{Job, Slot},
    translation_blocks::Blocks,
    translation_export_bake::{Data, Frozen, Map},
    translation_layer::Layer,
    translation_overrides::Table,
    State,
};
use std::sync::{atomic::Ordering, Arc};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{E_FAIL, HWND},
        UI::WindowsAndMessaging::{KillTimer, SetTimer},
    },
};

pub(super) const TIMER: usize = 0x4FA0;

#[derive(Clone)]
pub(super) struct Input {
    pub image: Image,
    pub blocks: Arc<Blocks>,
    pub map: Map,
    pub table: Table,
}

impl Input {
    pub(super) fn heavy(&self) -> bool {
        // Tiny interactive pins may publish immediately; keep both full-image
        // copying and text-layout count capped on that path.
        self.image.pixels.len() > 256 * 256 * 4 || self.blocks.items.len() > 2
    }
}

pub(super) enum Outcome {
    Initial,
    Mode(Arc<()>),
}

pub(super) struct Request {
    pub input: Input,
    pub source: Source,
    pub stamp: Stamp,
    pub outcome: Outcome,
}

type Work = Job<Result<Data>>;
#[derive(Default)]
pub(super) struct Owner {
    slot: Slot<Result<Data>>,
    waiting: Option<Request>,
    running: Option<(Request, Work)>,
}

impl Owner {
    pub(super) fn revoke(&mut self) {
        self.waiting = None;
        self.running = None; // Slot retires unfinished work without joining the UI thread.
    }

    pub(super) fn cancel_mode_change(&mut self) -> bool {
        let mode = |r: &Request| matches!(r.outcome, Outcome::Mode(_));
        if self.waiting.as_ref().is_some_and(mode)
            || self.running.as_ref().is_some_and(|(r, _)| mode(r))
        {
            self.revoke();
            true
        } else {
            false
        }
    }

    pub(super) fn reap_retired(&mut self) -> bool {
        self.slot.reap();
        self.waiting.is_none() && self.running.is_none() && self.slot.is_idle()
    }

    pub(super) unsafe fn submit(&mut self, hwnd: HWND, request: Request) -> Result<()> {
        if SetTimer(Some(hwnd), TIMER, 33, None) == 0 {
            return Err(Error::from_win32());
        }
        self.revoke();
        self.waiting = Some(request);
        Ok(())
    }

    fn step(&mut self) -> Option<(Request, Result<Data>)> {
        self.slot.reap();
        if let Some((_, job)) = self.running.as_mut() {
            let result = job.poll()?;
            let (request, _) = self.running.take().expect("completed translation bake");
            return Some((request, result.unwrap_or_else(|_| Err(E_FAIL.into()))));
        }
        let request = self.waiting.as_ref()?;
        let permit = crate::edit_worker_budget::Permit::acquire()?;
        let input = request.input.clone();
        match self
            .slot
            .start("otter-translation-bake", None, move |stop| {
                let _permit = permit;
                let _apartment = super::Apartment::new()?;
                Data::prepare_cancellable(
                    &input.image,
                    &input.blocks,
                    input.map,
                    input.table.load(&input.blocks.key),
                    || stop.load(Ordering::Acquire),
                )
            }) {
            Ok(Some(job)) => self.running = self.waiting.take().map(|r| (r, job)),
            Ok(None) => {}
            Err(error) => {
                return self
                    .waiting
                    .take()
                    .map(|r| (r, Err(Error::new(E_FAIL, error.to_string()))))
            }
        }
        None
    }
}

pub(super) unsafe fn revoke(hwnd: HWND, state: &State) {
    let mut cache = state.extension_overlay.borrow_mut();
    cache.bake.revoke();
    if cache.bake.reap_retired() {
        let _ = KillTimer(Some(hwnd), TIMER);
    }
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    if !state.lifetime.owns(hwnd) {
        return;
    }
    if !super::extension_overlay::current(state) {
        state.canvas.borrow_mut().translation_preparing = false;
        revoke(hwnd, state);
        return;
    }
    let done = {
        let mut cache = state.extension_overlay.borrow_mut();
        let owner = &mut cache.bake;
        let done = owner.step();
        if owner.reap_retired() {
            let _ = KillTimer(Some(hwnd), TIMER);
        }
        done
    };
    let Some((request, data)) = done else { return };
    let mut document = state.extension_document.borrow_mut();
    let mut canvas = state.canvas.borrow_mut();
    if !request.stamp.matches(&document)
        || !request
            .source
            .matches(&canvas.editor, state.resolved_display.borrow().as_ref())
        || state.anim_pin.borrow().is_some()
        || !canvas
            .extension_views
            .as_ref()
            .is_some_and(|views| views.active(&canvas, None, true))
    {
        if matches!(request.outcome, Outcome::Initial) {
            canvas.translation_preparing = false;
        }
        return;
    }
    let data = match data {
        Ok(data) => data,
        Err(error) => {
            eprintln!("native-translation-backdrop: {error}");
            return;
        }
    };
    let Input { blocks, table, .. } = request.input;
    let mode = table
        .load(&blocks.key)
        .map(|overrides| overrides.mode())
        .unwrap_or_default();
    match request.outcome {
        Outcome::Initial => {
            canvas.translation_preparing = false;
            canvas
                .extension_views
                .as_ref()
                .unwrap()
                .shared()
                .suppress_translation();
            canvas.translation = Some(Layer::new(request.source, blocks, data, mode));
        }
        Outcome::Mode(generation) => {
            let Some(layer) = canvas.translation.as_mut().filter(|layer| {
                Arc::ptr_eq(&generation, &layer.render.0.identity) && layer.editing.is_none()
            }) else {
                return;
            };
            layer.render = Frozen(Arc::new(data));
            layer.mode = mode;
            document.translation_changed(table);
        }
    }
    drop(canvas);
    drop(document);
    super::translation_hud::refresh(hwnd, state);
    if let Err(error) = super::hit_region::update(hwnd, state)
        .and_then(|_| super::translation_layer::redraw(hwnd, state))
    {
        eprintln!("native-translation-refresh: {error}");
    }
    super::tool_panel::refresh(hwnd);
}
