//! Local candidate before encoding. There is deliberately no socket, encoder,
//! cached texture fallback or constructor of receiver-presence evidence here.
use super::{Board, Receipt, Target, RECT};
use crate::{
    desktop::{display_composition, image::Image},
    device_authorization_lease::Lease,
    editor::DocumentStamp,
    live_relay_http::source::Publication,
    live_relay_viewer_identity::{Identity, Snapshot},
    pixels::{self, Pixels},
    viewport::{checked_image_bytes, Point},
};
use std::num::NonZeroU64;

/// The capture owner supplies only the already-selected physical tile, not a
/// desktop-sized fallback. The mask producer must inspect this exact frame.
pub(in crate::desktop::whiteboard_overlay) struct Frame<'a> {
    source: &'a Identity,
    sequence: NonZeroU64,
    captured: u64, // frame-source timestamp in the selection's monotonic domain
    target: Target,
    region: RECT,
    tile: &'a Image,
}
pub(in crate::desktop::whiteboard_overlay) struct Coverage<'a> {
    frame: &'a Frame<'a>,
    // One decision per pixel: 0=opaque concealment, 1=admitted. Any other
    // value rejects the whole candidate; absent coverage is never "all clear".
    decisions: &'a [u8],
    policy: NonZeroU64,
}
impl<'a> Frame<'a> {
    pub(in crate::desktop::whiteboard_overlay) fn selected(
        source: &'a Identity,
        sequence: NonZeroU64,
        captured: u64,
        target: Target,
        region: RECT,
        tile: &'a Image,
    ) -> Self {
        Self {
            source,
            sequence,
            captured,
            target,
            region,
            tile,
        }
    }
    /// Local mask producer only. The borrow ties its decision plane to this
    /// specific immutable tile instance; a sibling tile cannot reuse it.
    pub(in crate::desktop::whiteboard_overlay) fn coverage(
        &'a self,
        decisions: &'a [u8],
        policy: NonZeroU64,
    ) -> Coverage<'a> {
        Coverage {
            frame: self,
            decisions,
            policy,
        }
    }
}
fn masked(image: &Image, decisions: &[u8]) -> Option<Image> {
    let n = checked_image_bytes(image.width, image.height)?;
    if n != image.pixels.len()
        || n > crate::live_relay_frame::MAX_FRAME_BYTES
        || n / 4 != decisions.len()
    {
        return None;
    }
    let mut lease = pixels::reserve(n)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(n).ok()?;
    if !lease.grow_to(bytes.capacity()) {
        return None;
    }
    for (px, decision) in image.pixels.chunks_exact(4).zip(decisions) {
        match decision {
            0 => bytes.extend_from_slice(&[0, 0, 0, 255]),
            // Reject invalid PBGRA instead of forwarding hidden RGB under
            // transparent pixels to a raw decoder.
            1 if px[..3].iter().all(|v| *v <= px[3]) => bytes.extend_from_slice(px),
            _ => return None,
        }
    }
    Some(Image {
        width: image.width,
        height: image.height,
        pixels: Pixels::from_reserved(bytes, lease),
    })
}
// Bound once at explicit region/whole-display confirmation. Reuse the board
// owner's physical display receipt; never treat equal dimensions as identity.
pub(in crate::desktop::whiteboard_overlay) struct Candidate<'a> {
    publication: &'a Publication,
    lease: &'a Lease,
    origin: &'a str,
    selected: Receipt,
    identity: Identity,
    viewer: &'a str,
    revision: u64,
    last: u64,
    observed: u64,
    closed: bool,
}
impl<'a> Candidate<'a> {
    pub(in crate::desktop::whiteboard_overlay) fn confirm(
        publication: &'a Publication,
        lease: &'a Lease,
        origin: &'a str,
        state: &Snapshot,
        selected: Receipt,
        board: &Board,
        now: u64,
        wall_ms: u64,
    ) -> Option<Self> {
        lease.validate(origin, wall_ms).ok()?;
        let target = selected.target;
        let r = selected.region;
        if !selected.fresh(board.handoff_target(target.display, target.dpi), now)
            || publication.size() != [(r.right - r.left) as u32, (r.bottom - r.top) as u32]
        {
            return None;
        }
        Some(Self {
            publication,
            lease,
            origin,
            viewer: publication.board_viewer(state, lease.device_id())?,
            identity: state.identity().clone(),
            revision: state.revision(),
            selected,
            last: 0,
            observed: now,
            closed: false,
        })
    }
    fn valid(&self, board: &Board, observed: &Snapshot, now: u64, wall: u64) -> bool {
        let t = self.selected.target;
        self.lease.validate(self.origin, wall).is_ok()
            && observed.identity() == &self.identity
            && observed.revision() >= self.revision
            && self
                .publication
                .board_viewer(observed, self.lease.device_id())
                == Some(self.viewer)
            && self
                .selected
                .fresh(board.handoff_target(t.display, t.dpi), now)
            && board.pass.get().is_none()
    }
    /// `observe` belongs to the trusted local session owner, not the frame or
    /// remote peer. Recheck after rendering before publishing to memory.
    fn prepare<'s>(
        &mut self,
        board: &Board,
        stamp: &DocumentStamp,
        frame: &Frame<'_>,
        mask: Option<Coverage<'_>>,
        mut observe: impl FnMut() -> Option<(&'s Snapshot, Target, NonZeroU64, u64, u64)>,
    ) -> Option<Image> {
        if self.closed {
            return None;
        }
        self.closed = true; // failure/interrupt burns the selection, including old cached frames
        let (state, current, policy, now, wall) = observe()?;
        let r = self.selected.region;
        if current != self.selected.target
            || now < self.observed
            || !self.valid(board, state, now, wall)
            || frame.source != &self.identity
            || frame.target != self.selected.target
            || frame.region != r
            || !(self.selected.issued..=now).contains(&frame.captured)
            || frame.sequence.get() <= self.last
            || self.publication.size() != [frame.tile.width, frame.tile.height]
        {
            return None;
        }
        let coverage = mask?;
        if !std::ptr::eq(coverage.frame, frame) || coverage.policy != policy {
            return None;
        }
        let mut editor = {
            let ink = board.ink.borrow();
            if !stamp.matches(&ink.editor)
                || ink.editor.draft().is_some()
                || ink.editor.layers().is_some()
            {
                return None;
            }
            ink.editor.export_overlay_snapshot()
        };
        let offset = Point {
            x: (frame.target.bounds.left - r.left) as f32,
            y: (frame.target.bounds.top - r.top) as f32,
        };
        for i in 0..editor.elements().len() {
            editor.translate(i, offset).ok()?;
        }
        let flat = masked(frame.tile, coverage.decisions)?;
        let out =
            display_composition::compose(&flat, &editor, self.lease.preparation_cancel()).ok()?;
        let out = masked(&out, coverage.decisions)?;
        let (end, end_target, end_policy, time, end_wall) = observe()?;
        if end_target != current
            || end_policy != policy
            || time < now
            || end_wall < wall
            || end.revision() < state.revision()
            || !self.valid(board, end, time, end_wall)
            || !stamp.matches(&board.ink.borrow().editor)
            || board.ink.borrow().editor.draft().is_some()
        {
            return None;
        }
        self.last = frame.sequence.get();
        self.revision = end.revision();
        self.observed = time;
        self.closed = false;
        Some(out)
    }
}
/// A concrete, single-slot memory destination. There is no transport trait
/// that could silently replace this receiver with the raw media socket.
pub(in crate::desktop::whiteboard_overlay) struct MemoryReceiver {
    session: Identity,
    device: String,
    latest: Option<Image>,
}
impl MemoryReceiver {
    pub(in crate::desktop::whiteboard_overlay) fn new(session: Identity, device: String) -> Self {
        Self {
            session,
            device,
            latest: None,
        }
    }
    pub(in crate::desktop::whiteboard_overlay) fn receive<'s>(
        &mut self,
        candidate: &mut Candidate<'_>,
        board: &Board,
        stamp: &DocumentStamp,
        frame: &Frame<'_>,
        mask: Option<Coverage<'_>>,
        observe: impl FnMut() -> Option<(&'s Snapshot, Target, NonZeroU64, u64, u64)>,
    ) -> Option<&Image> {
        self.latest = None;
        if self.device != candidate.viewer || self.session != candidate.identity {
            candidate.closed = true;
            return None;
        }
        self.latest = candidate.prepare(board, stamp, frame, mask, observe);
        self.latest.as_ref()
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "whiteboard_live_candidate_tests.rs"]
mod tests;
