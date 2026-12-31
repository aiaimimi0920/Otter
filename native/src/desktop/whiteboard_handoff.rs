//! Stack-owned transfer between two modal lifetimes. Holds committed vectors
//! only; neither an HWND, desktop pixels, nor a capture provider is retained.
use super::*;
#[path = "whiteboard_pin_delivery.rs"]
pub(super) mod delivery;
// A memory destination only; never convert a NewPin permit to a viewer grant.
#[path = "whiteboard_live_candidate.rs"]
pub(super) mod live_candidate;
use crate::editor::{Editor, Tool};
use std::{
    cell::OnceCell,
    sync::atomic::{AtomicU64, Ordering},
};

const LIFETIME: u64 = 15_000;
static NEXT: AtomicU64 = AtomicU64::new(1);
#[derive(Default)]
pub(super) struct Origin {
    generation: OnceCell<Option<u64>>,
    taken: Cell<bool>,
}
impl Origin {
    fn generation(&self) -> Option<u64> {
        *self.generation.get_or_init(|| {
            NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .ok()
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Target {
    pub display: u64,
    pub bounds: RECT,
    pub dpi: u32,
    pub generation: u64,
}
pub(super) struct Receipt {
    target: Target,
    region: RECT,
    issued: u64,
    expires: u64,
}
impl Receipt {
    pub(super) fn issue(target: Target, region: RECT, issued: u64, until: u64) -> Option<Self> {
        let b = target.bounds;
        if target.display == 0
            || target.dpi == 0
            || target.generation == 0
            || issued >= until
            || region.left < b.left
            || region.top < b.top
            || region.right > b.right
            || region.bottom > b.bottom
        {
            return None;
        }
        let w = u32::try_from(region.right.checked_sub(region.left)?).ok()?;
        let h = u32::try_from(region.bottom.checked_sub(region.top)?).ok()?;
        crate::viewport::checked_image_bytes(w, h)?;
        Some(Self {
            target,
            region,
            issued,
            expires: until.min(issued.saturating_add(2000)),
        })
    }
    pub(super) fn fresh(&self, current: Option<Target>, now: u64) -> bool {
        current == Some(self.target) && (self.issued..self.expires).contains(&now)
    }
    pub(super) fn consume(self, current: Option<Target>, now: u64) -> Option<RECT> {
        self.fresh(current, now).then_some(self.region)
    }
}
impl Board {
    pub(super) fn handoff_target(&self, display: u64, dpi: u32) -> Option<Target> {
        let b = self.bounds;
        if self.closed.get()
            || self.handoff.taken.get()
            || display == 0
            || dpi == 0
            || !(1..=32767).contains(&b.right.checked_sub(b.left)?)
            || !(1..=32767).contains(&b.bottom.checked_sub(b.top)?)
        {
            return None;
        }
        Some(Target {
            display,
            bounds: b,
            dpi,
            generation: self.handoff.generation()?,
        })
    }
}
// Private construction prevents parking a free-standing snapshot indefinitely.
// The selector must poll `valid` on its timer as well as before confirmation.
struct Pending {
    vectors: RefCell<Option<Editor>>,
    target: Target,
    start: u64,
    until: u64,
}
impl Pending {
    fn freeze(board: &Board, target: Target, start: u64) -> Option<Self> {
        let until = start.checked_add(LIFETIME)?;
        if board.handoff_target(target.display, target.dpi) != Some(target)
            || board.pass.get().is_some()
        {
            return None;
        }
        let ink = board.ink.borrow();
        let e = &ink.editor;
        if e.draft().is_some()
            || e.layers().is_some()
            || e.elements().is_empty()
            || e.elements().len() > ink::SHAPES
            || e.elements().iter().any(|s| {
                !matches!(
                    s.tool,
                    Tool::Paintbrush | Tool::Arrow | Tool::Rectangle | Tool::SpotEllipse
                ) || s.points.len() > ink::POINTS
                    || s.brush_weights.len() > ink::POINTS
                    || s.text.is_some()
                    || s.blur.is_some()
                    || s.solid_mask.is_some()
                    || s.effect_rect
                    || s.serial_arrow_tip.is_some()
                    || s.lens.is_some()
            })
        {
            return None;
        }
        board.handoff.taken.set(true);
        Some(Self {
            vectors: RefCell::new(Some(e.export_overlay_snapshot())),
            target,
            start,
            until,
        })
    }
    fn valid(&self, current: Option<Target>, now: u64) -> Option<Target> {
        if current != Some(self.target) || !(self.start..self.until).contains(&now) {
            self.vectors.take();
        }
        self.vectors.borrow().as_ref().map(|_| self.target)
    }
}
/// Explicit caller owns retirement. No pending entry is stored on either
/// window; unwinding, cancellation or failed teardown drops it on return.
pub(super) fn transfer(
    board: &Board,
    target: Target,
    route: delivery::Route,
    current: impl Fn() -> Option<Target>,
    now: impl Fn() -> u64,
    retire: impl FnOnce() -> bool,
    select: impl FnOnce(&dyn Fn() -> Option<Target>) -> Option<Receipt>,
) -> Option<delivery::Confirmed> {
    if current() != Some(target) {
        return None;
    }
    let p = Pending::freeze(board, target, now())?;
    if !retire() || !board.closed.get() {
        return None;
    }
    let valid = || p.valid(current(), now());
    valid()?;
    let receipt = select(&valid)?;
    let target = current();
    let finished = now();
    if receipt.issued < p.start {
        return None;
    }
    if !receipt.fresh(p.valid(target, finished), finished) {
        return None;
    }
    Some(delivery::Confirmed::new(
        receipt,
        route,
        p.vectors.into_inner()?,
        finished,
        p.until,
    ))
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "whiteboard_handoff_tests.rs"]
mod tests;
