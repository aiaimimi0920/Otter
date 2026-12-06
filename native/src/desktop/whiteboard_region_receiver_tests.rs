//! Opt-in localhost joint test; the launcher owns the daemon and both throwaway
//! Device credentials. No desktop, endpoint discovery, ordinary relay or token renewal.
use super::super::{toolbar, Panel, RECT, WM_LBUTTONDOWN, WM_LBUTTONUP, WPARAM};
use super::*;
use crate::{
    capture_wgc::live::region_frame::SyntheticRegion, live_frames::Source, live_texture::Texture,
};
use serde::Deserialize;
#[derive(Deserialize)]
struct Fixture {
    port: u16,
    session: String,
    source: String,
    viewer: String,
    st: String,
    vt: String,
    snapshot: serde_json::Value,
}
impl Fixture {
    fn target(&self) -> transport::Target {
        transport::Target::fixture(
            self.port,
            &self.session,
            &self.source,
            &self.viewer,
            &self.snapshot,
        )
        .unwrap()
    }
    fn dial(&self, viewer: bool) -> Option<Socket> {
        self.target()
            .dial(if viewer { &self.vt } else { &self.st }, viewer)
    }
    fn offer(&self, board: &Board) -> Option<Offer> {
        self.target().offer(board, &self.st)
    }
    fn viewer(&self) -> (Socket, Uuid) {
        let mut ws = self.dial(true).unwrap();
        let Message::Text(id) = ws.read().unwrap() else {
            panic!("missing challenge")
        };
        assert_eq!(
            exchange(&mut ws, format!("ready:{id}")),
            Message::Text("ready".into())
        );
        (ws, Uuid::parse_str(&id).unwrap())
    }
}
fn exchange(ws: &mut Socket, text: String) -> Message {
    ws.send(Message::Text(text)).unwrap();
    ws.read().unwrap()
}
struct Region {
    board: Board,
    src: Source<Texture>,
    sel: SyntheticRegion,
    _ordinary: crate::live_frames::Consumer<Texture>,
}
impl Region {
    fn new() -> Self {
        let r = RECT {
            left: 0,
            top: 0,
            right: 96,
            bottom: 128,
        };
        let mut sel = SyntheticRegion::new(r);
        let tile = sel.sample(texture(3), confirmation_boundary().unwrap());
        let panel = Panel::new(tile.region_capture().unwrap().clone());
        let src = Source::new();
        let cursor = src.subscribe().unwrap();
        panel.stream.borrow_mut().source = Some(cursor.observe());
        src.publish(tile).unwrap();
        let mut board = Board::new(r);
        board.region = Some(panel);
        Self {
            board,
            src,
            sel,
            _ordinary: cursor,
        }
    }
    fn mark(&self) {
        let p = self.board.region.as_ref().unwrap();
        p.begin(&self.board);
        p.pointer(&self.board, WM_LBUTTONDOWN, WPARAM(1), 5, 5);
        p.pointer(&self.board, WM_LBUTTONUP, WPARAM(0), 16, 16);
        p.presented();
        p.confirm(&self.board, confirmation_boundary().ok());
    }
    fn sample(&mut self, v: u8) {
        let tile = self
            .sel
            .sample(texture(v), confirmation_boundary().unwrap());
        self.src.publish(tile).unwrap();
    }
}
fn texture(v: u8) -> Texture {
    crate::live_relay_source_runtime::test_texture::texture([96, 128], [v, 12, 30, 255])
}
#[test]
#[ignore = "requires isolated Loom protected receiver; run scripts/test-f13-loopback.py"]
fn synthetic_region_pixels_revoke_and_reconnect_over_candidate() {
    let f: Fixture =
        serde_json::from_str(&std::env::var("OTTER_F13_FIXTURE").expect("isolated launcher"))
            .unwrap();
    let mut r = Region::new();
    assert!(f.offer(&r.board).is_none(), "no ready receiver");
    let (_wrong, old) = f.viewer();
    let (mut viewer, gen) = f.viewer();
    let offer = f.offer(&r.board).unwrap();
    r.mark();
    assert!(offer.confirm(&r.board, &f.viewer, old).is_none());
    assert_ne!(old, gen);
    drop(viewer);
    // The source already has a texture before this grant. It must not be sent.
    r = Region::new();
    let (mut stale_viewer, id) = f.viewer();
    let offer = f.offer(&r.board).unwrap();
    r.mark();
    let mut stale = offer.confirm(&r.board, &f.viewer, id).unwrap();
    assert!(stale.publish(&r.board).is_none());
    let _ = stale_viewer.send(Message::Text("next".into()));
    assert!(!matches!(stale_viewer.read(), Ok(Message::Binary(_))));
    let mut prior = None;
    for (i, v) in [43, 97, 113].into_iter().enumerate() {
        r = Region::new();
        let (ws, id) = f.viewer();
        viewer = ws;
        if let Some(old) = prior {
            assert_ne!(old, id)
        }
        prior = Some(id);
        assert_eq!(
            exchange(&mut viewer, "next".into()),
            Message::Text("ungranted".into())
        );
        let offer = f.offer(&r.board).unwrap();
        if i == 0 {
            let mut ink = r.board.ink.borrow_mut();
            ink.select(toolbar::Action::Pen);
            for (msg, x) in [(WM_LBUTTONDOWN, 8.), (WM_LBUTTONUP, 38.)] {
                ink.input(msg, crate::viewport::Point { x, y: 10. })
                    .unwrap();
            }
        }
        r.mark();
        let mut sender = offer.confirm(&r.board, &f.viewer, id).unwrap();
        assert_eq!(
            exchange(&mut viewer, "next".into()),
            Message::Text("empty".into())
        );
        r.sample(v);
        let p = r.board.region.as_ref().unwrap();
        let frame = p.stream.borrow().source.as_ref().unwrap().latest().unwrap();
        let expected = output::Work::prepare(&r.board, frame, None)
            .unwrap()
            .render(&AtomicBool::new(false))
            .unwrap();
        sender.publish(&r.board).unwrap();
        let Message::Binary(bytes) = exchange(&mut viewer, "next".into()) else {
            panic!("no frame")
        };
        let env = crate::live_relay_frame::decode_envelope(&bytes).unwrap();
        assert_eq!(
            (
                env.metadata.width,
                env.metadata.height,
                env.metadata.frame_id
            ),
            (96, 128, 1)
        );
        assert_eq!(env.payload, &*expected.pixels);
        let at = |x: usize, y: usize| &env.payload[(96 * y + x) * 4..(96 * y + x) * 4 + 4];
        assert_eq!(at(10, 10), [0, 0, 0, 255]);
        assert_eq!(at(80, 60), [v, 12, 30, 255]);
        assert_eq!(
            at(25, 10) == [v, 12, 30, 255],
            i != 0,
            "previous ink cannot carry over"
        );
        r.sample(v + 1);
        sender.publish(&r.board).unwrap();
        if i == 0 {
            sender.revoke().unwrap()
        } else if i == 1 {
            let (mut replacement, new) = f.viewer();
            assert_ne!(id, new);
            r.sample(200);
            assert!(
                sender.publish(&r.board).is_none(),
                "retired socket must not acknowledge"
            );
            assert_eq!(
                exchange(&mut replacement, "next".into()),
                Message::Text("ungranted".into())
            );
        } else {
            r.board.region.as_ref().unwrap().revoke();
            assert!(sender.publish(&r.board).is_none())
        }
        // After observed retirement no new read may return pixels. A raw TCP
        // shutdown alone is not a synchronous remote revocation receipt.
        if i == 0 {
            let _ = viewer.send(Message::Text("next".into()));
            assert!(!matches!(viewer.read(), Ok(Message::Binary(_))))
        }
    }
}
#[test]
fn legacy_endpoint_or_negative_grant_closes_without_queuing_another_request() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        time::Duration,
    };
    use tungstenite::handshake::server::{Request, Response};
    for legacy in [true, false] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            let (mut tcp, _) = listener.accept().unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            if legacy {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let mut b = [0];
                    tcp.read_exact(&mut b).unwrap();
                    head.push(b[0]);
                    assert!(head.len() < 4096)
                }
                assert!(head.starts_with(b"GET /v1/live/protected-media?"));
                tcp.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            } else {
                let mut ws = tungstenite::accept_hdr(tcp, |req: &Request, mut resp: Response| {
                    assert_eq!(req.uri().path(), "/v1/live/protected-media");
                    resp.headers_mut()
                        .insert("sec-websocket-protocol", PROFILE.parse().unwrap());
                    Ok(resp)
                })
                .unwrap();
                let id = "b8aa87e5-5ed1-49f7-b34d-d526e25d24d5";
                ws.send(Message::Text(id.into())).unwrap();
                assert_eq!(ws.read().unwrap(), Message::Text(format!("grant:{id}")));
                ws.send(Message::Text("ungranted".into())).unwrap();
                assert_peer_closed(ws.read());
            }
            listener
        });
        let f = Fixture {
            port,
            session: "test".into(),
            source: "s".into(),
            viewer: "v".into(),
            st: "synthetic".into(),
            vt: "fixture".into(),
            snapshot: serde_json::json!({"epoch":1,"closed":false,"directView":true,"session":{"regionAnchor":"screen","sourceRegion":{"x":0,"y":0,"width":96,"height":128},"frameStream":{"width":96,"height":128},"sourceKind":"region","sessionId":"test","protocolVersion":"loom.live.v1","sourceDeviceId":"s","sourceHookId":"test","revision":1,"viewerDevices":["v"]}}),
        };
        let r = Region::new();
        let offer = f.offer(&r.board);
        if legacy {
            assert!(offer.is_none())
        } else {
            let offer = offer.unwrap();
            let id = offer.generation;
            r.mark();
            assert!(offer.confirm(&r.board, "v", id).is_none());
        }
        let listener = peer.join().unwrap();
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
#[test]
fn retired_rule_cannot_be_rebound_after_failed_grant_or_revoke() {
    use std::{net::TcpListener, time::Duration};
    use tungstenite::handshake::server::{Request, Response};
    for revoke in [false, true] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            let accept_ws = |id: &str| {
                let (tcp, _) = listener.accept().unwrap();
                tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut ws = tungstenite::accept_hdr(tcp, |req: &Request, mut resp: Response| {
                    assert_eq!(req.uri().path(), "/v1/live/protected-media");
                    resp.headers_mut()
                        .insert("sec-websocket-protocol", PROFILE.parse().unwrap());
                    Ok(resp)
                })
                .unwrap();
                ws.send(Message::Text(id.into())).unwrap();
                ws
            };
            let id1 = "b8aa87e5-5ed1-49f7-b34d-d526e25d24d5";
            let id2 = "c9bb98f6-6fe2-49f7-b34d-d526e25d24d6";
            let mut ws1 = accept_ws(id1);
            let mut ws2 = accept_ws(id2);
            assert_eq!(ws1.read().unwrap(), Message::Text(format!("grant:{id1}")));
            if revoke {
                ws1.send(Message::Text("granted".into())).unwrap();
                assert_eq!(ws1.read().unwrap(), Message::Text("revoke".into()));
                ws1.send(Message::Text("revoked".into())).unwrap();
            } else {
                ws1.send(Message::Text("ungranted".into())).unwrap();
                assert_peer_closed(ws1.read());
            }
            assert_peer_closed(ws2.read());
        });
        let f = Fixture {
            port,
            session: "test".into(),
            source: "s".into(),
            viewer: "v".into(),
            st: "synthetic".into(),
            vt: "fixture".into(),
            snapshot: serde_json::json!({"epoch":1,"closed":false,"directView":true,"session":{"regionAnchor":"screen","sourceRegion":{"x":0,"y":0,"width":96,"height":128},"frameStream":{"width":96,"height":128},"sourceKind":"region","sessionId":"test","protocolVersion":"loom.live.v1","sourceDeviceId":"s","sourceHookId":"test","revision":1,"viewerDevices":["v"]}}),
        };
        let r = Region::new();
        let o1 = f.offer(&r.board).unwrap();
        let o2 = f.offer(&r.board).unwrap();
        r.mark();
        let (id1, id2) = (o1.generation, o2.generation);
        if revoke {
            let sender = o1.confirm(&r.board, "v", id1).unwrap();
            sender.revoke().unwrap();
        } else {
            assert!(o1.confirm(&r.board, "v", id1).is_none());
        }
        assert!(o2.confirm(&r.board, "v", id2).is_none());
        peer.join().unwrap();
    }
}

fn assert_peer_closed(result: Result<Message, tungstenite::Error>) {
    match result {
        Err(tungstenite::Error::Protocol(
            tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
        )) => {}
        Err(tungstenite::Error::Io(error))
            if error.kind() == std::io::ErrorKind::ConnectionReset => {}
        other => panic!("Expected the retired peer to close, got {other:?}"),
    }
}
