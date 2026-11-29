//! Final local publication point. Observations are supplied by the trusted
//! owner, not inferred from an image's dimensions. No platform frame supplier.
use super::{Editor, Receipt, Target, RECT};
use crate::{
    desktop::{display_composition, image::Image},
    viewport::{checked_image_bytes, Point},
};
use std::{num::NonZeroU64, rc::Rc, sync::atomic::AtomicBool};

// Allocation identity avoids HWND reuse. A route keeps its reservation identity
// alive, not a window, surface, pixel buffer or executable callback.
pub(in super::super) struct NewPin {
    id: Rc<()>,
    image: Option<Image>,
}
impl NewPin {
    pub(in super::super) fn reserve() -> Self {
        Self {
            id: Rc::new(()),
            image: None,
        }
    }
    pub(in super::super) fn route(&self, source: NonZeroU64, generation: NonZeroU64) -> Route {
        Route {
            pin: self.id.clone(),
            source,
            generation,
        }
    }
    pub(in super::super) fn into_image(self) -> Option<Image> {
        self.image
    }
}
#[derive(Clone)]
pub(in super::super) struct Route {
    pin: Rc<()>,
    source: NonZeroU64,
    generation: NonZeroU64,
}
#[derive(Clone, Copy, PartialEq)]
pub(in super::super) struct FrameKey {
    pub target: Target,
    pub region: RECT,
    pub source: NonZeroU64,
    pub generation: NonZeroU64,
}
pub(in super::super) struct Confirmed {
    receipt: Receipt,
    route: Route,
    vectors: Editor,
    observed: u64,
    until: u64,
}
impl Confirmed {
    pub(super) fn new(
        receipt: Receipt,
        route: Route,
        vectors: Editor,
        observed: u64,
        until: u64,
    ) -> Self {
        Self {
            receipt,
            route,
            vectors,
            observed,
            until,
        }
    }
    /// `permit` is a fresh observation of the still-authorized source, region
    /// and destination. The frame's own key comes from its supplier, not this
    /// observation. Success and failure both consume the vectors.
    pub(in super::super) fn deliver(
        mut self,
        pin: &mut NewPin,
        mut permit: impl FnMut() -> Option<(Route, Target, RECT, u64)>,
        read: impl FnOnce(RECT) -> Option<(FrameKey, Image)>,
    ) -> Option<()> {
        if pin.image.is_some() || !Rc::ptr_eq(&pin.id, &self.route.pin) {
            return None;
        }
        let key = FrameKey {
            target: self.receipt.target,
            region: self.receipt.region,
            source: self.route.source,
            generation: self.route.generation,
        };
        let mut permitted = || {
            let (route, target, region, now) = permit()?;
            if !Rc::ptr_eq(&route.pin, &self.route.pin)
                || route.source != key.source
                || route.generation != key.generation
                || region != key.region
                || now < self.observed
                || now >= self.until
                || !self.receipt.fresh(Some(target), now)
            {
                return None;
            }
            self.observed = now;
            Some(())
        };
        permitted()?;
        let (actual, tile) = read(key.region)?;
        if actual != key {
            return None;
        }
        let r = key.region;
        let w = u32::try_from(r.right.checked_sub(r.left)?).ok()?;
        let h = u32::try_from(r.bottom.checked_sub(r.top)?).ok()?;
        if (tile.width, tile.height, tile.pixels.len()) != (w, h, checked_image_bytes(w, h)?) {
            return None;
        }
        // Both spaces use physical pixels. Rescaling by DPI a second time
        // would move annotations when a display has fractional scaling.
        let offset = Point {
            x: key.target.bounds.left.checked_sub(r.left)? as f32,
            y: key.target.bounds.top.checked_sub(r.top)? as f32,
        };
        for i in 0..self.vectors.elements().len() {
            self.vectors.translate(i, offset).ok()?;
        }
        let out =
            display_composition::compose(&tile, &self.vectors, &AtomicBool::new(false)).ok()?;
        permitted()?;
        pin.image = Some(out);
        Some(())
    }
}
