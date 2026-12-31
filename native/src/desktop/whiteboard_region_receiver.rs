//! Candidate only. No ordinary relay/retry cursor. Only Work's post-mask output
//! can become a binary message; socket operations never run in a window callback.
use super::{confirmation_boundary, output, Board, ReceiverSlot, Rule, Stamp};
use crate::{
    live_relay_frame::{Codec, ColorSpace, Metadata},
    live_relay_viewer_identity::Snapshot,
};
use std::{net::TcpStream, rc::Rc, sync::atomic::AtomicBool};
use tungstenite::{Message, WebSocket};
use uuid::Uuid;
const PROFILE: &str = "loom.live.protected.v1";
const LIMIT: usize = 8 * 1024 * 1024;
type Socket = WebSocket<TcpStream>;
#[path = "whiteboard_receiver_transport.rs"]
mod transport;

// Only the opt-in fixture constructs a negotiated socket. The ordinary Device
// transport still rejects plaintext, including loopback, without exception.
struct Offer {
    socket: Socket,
    generation: Uuid,
    selection: Stamp,
    after: i64,
    epoch: u64,
    viewer: String,
}
impl Offer {
    fn read(
        mut socket: Socket,
        board: &Board,
        state: &Snapshot,
        source: &str,
        viewer: &str,
    ) -> Option<Self> {
        if !socket.get_ref().peer_addr().ok()?.ip().is_loopback()
            || state.identity().source_device() != source
            || state.sole_viewer() != Some(viewer)
            || source == viewer
        {
            return None;
        }
        let panel = board.region.as_ref()?;
        // A new connection cannot inherit a previous approved drawing or mask.
        let ink = board.ink.borrow();
        if panel.rule.borrow().is_some()
            || !ink.editor.elements().is_empty()
            || ink.editor.draft().is_some()
            || ink.editor.layers().is_some()
            || ink.editor.history_state() != (false, false)
        {
            return None;
        }
        let Message::Text(id) = socket.read().ok()? else {
            return None;
        };
        let generation = Uuid::parse_str(&id).ok()?;
        if generation.is_nil() || generation.to_string() != id {
            return None;
        }
        Some(Self {
            socket,
            generation,
            selection: panel.selection.clone(),
            after: confirmation_boundary().ok()?,
            epoch: state.identity().epoch(),
            viewer: viewer.into(),
        })
    }
    fn confirm(
        mut self,
        board: &Board,
        chosen_viewer: &str,
        chosen_generation: Uuid,
    ) -> Option<Sender> {
        let p = board.region.as_ref()?;
        let rule = p.rule.borrow().clone()?;
        if chosen_viewer != self.viewer
            || chosen_generation != self.generation
            || !p.selection.same_selection(&self.selection)
            || rule.after <= self.after
            || !output::current(board, &rule)
            || !rule.receiver.borrow().is_unbound()
        {
            return None;
        }
        let peer = self.socket.get_ref().try_clone().ok()?;
        *rule.receiver.borrow_mut() = ReceiverSlot::Retired;
        self.socket
            .send(Message::Text(format!("grant:{}", self.generation)))
            .ok()?;
        if self.socket.read().ok()? != Message::Text("granted".into()) {
            return None;
        }
        let after = confirmation_boundary().ok()?;
        if !output::current(board, &rule) {
            return None;
        }
        *rule.receiver.borrow_mut() = ReceiverSlot::Active(peer);
        Some(Sender {
            socket: Some(self.socket),
            rule,
            after,
            last: None,
            epoch: self.epoch,
            seq: 0,
        })
    }
}
struct Sender {
    socket: Option<Socket>,
    rule: Rc<Rule>,
    after: i64,
    last: Option<Stamp>,
    epoch: u64,
    seq: u64,
}
impl Sender {
    // Take ownership first: every error retires the transport, with no flush or
    // replay on a different socket. There is no API accepting a caller's image.
    fn publish(&mut self, board: &Board) -> Option<()> {
        let result = self.publish_one(board);
        if result.is_none() {
            self.disconnect()
        }
        result
    }
    fn disconnect(&self) {
        self.rule.receiver.borrow_mut().retire();
    }
    fn publish_one(&mut self, board: &Board) -> Option<()> {
        let mut ws = self.socket.take()?;
        let p = board.region.as_ref()?;
        let frame = p.stream.borrow().source.as_ref()?.latest()?;
        let stamp = frame.resource.region_capture()?.clone();
        let time = stamp.captured_100ns();
        if time <= self.after
            || !output::current(board, &self.rule)
            || !self.rule.receiver.borrow().is_active()
        {
            return None;
        }
        let flat = output::Work::prepare(board, frame, self.last.as_ref())?
            .render(&AtomicBool::new(false))?;
        let n = flat.pixels.len();
        if n > LIMIT {
            return None;
        }
        let seq = self.seq.checked_add(1)?;
        let ms = u64::try_from(time).ok()? / 10_000;
        let header = Metadata {
            epoch: self.epoch,
            frame_id: seq,
            capture_timestamp_ms: ms,
            encode_timestamp_ms: u64::try_from(confirmation_boundary().ok()?).ok()? / 10_000,
            width: flat.width,
            height: flat.height,
            dropped_frames: 0,
            keyframe: true,
            color_space: ColorSpace::Srgb,
            codec: Codec::RawBgra,
        }
        .encode_header(n)
        .ok()?;
        let mut lease = crate::pixels::reserve(n + header.len())?;
        let mut data = Vec::new();
        data.try_reserve_exact(n + header.len()).ok()?;
        if !lease.grow_to(data.capacity()) {
            return None;
        }
        data.extend_from_slice(&header);
        data.extend_from_slice(&flat.pixels);
        let current = p.stream.borrow().source.as_ref()?.latest()?;
        if !current.resource.region_capture()?.same_selection(&stamp)
            || !output::current(board, &self.rule)
            || !self.rule.receiver.borrow().is_active()
        {
            return None;
        }
        ws.send(Message::Binary(data)).ok()?;
        if ws.read().ok()? != Message::Text("published".into()) {
            return None;
        }
        self.seq = seq;
        self.last = Some(stamp);
        self.socket = Some(ws);
        Some(())
    }
    fn revoke(mut self) -> Option<()> {
        let mut ws = self.socket.take()?;
        ws.send(Message::Text("revoke".into())).ok()?;
        (ws.read().ok()? == Message::Text("revoked".into())).then_some(())
    }
}
impl Drop for Sender {
    fn drop(&mut self) {
        self.disconnect();
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "whiteboard_region_receiver_tests.rs"]
mod tests;
