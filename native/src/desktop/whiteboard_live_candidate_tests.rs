//! All tiles, devices, control snapshots and clocks are synthetic. No socket,
//! HWND, capture API, account store or microphone enters this fixture.
use super::super::super::{toolbar, WM_LBUTTONDOWN, WM_LBUTTONUP};
use super::*;
use crate::{
    device_authorization_lease::Grant, device_identity::Identity as Device,
    device_session_attempt::Attempt,
};
const ORIGIN: &str = "https://fixture.invalid";
fn grant() -> Grant {
    let mut id = Device::generate().unwrap();
    id.bind("source").unwrap();
    Grant::new(
        Attempt::new(&id, ORIGIN)
            .unwrap()
            .challenge(
                200,
                br#"{"deviceId":"source","challengeId":"id","challenge":"fixture"}"#,
            )
            .unwrap()
            .finish(
                200,
                br#"{"deviceId":"source","token":"synthetic","expiresAtMs":10000}"#,
                0,
            )
            .unwrap(),
    )
}
fn membership(p: &Publication, viewer: &str) -> Snapshot {
    let body = serde_json::json!({"session":{"protocolVersion":"loom.live.v1","sessionId":p.session(),
        "sourceDeviceId":"source","sourceHookId":"board","revision":1,"viewerDevices":[viewer]},"epoch":1,"closed":false});
    Snapshot::parse(&serde_json::to_vec(&body).unwrap(), p.session()).unwrap()
}
#[test]
fn direct_memory_receiver_gets_only_current_flat_full_or_region_pixels() {
    let mut grant = grant();
    let lease = grant.lease(ORIGIN, 5).unwrap();
    for left in [-32, -24] {
        let bounds = RECT {
            left: -32,
            top: 0,
            right: 0,
            bottom: 24,
        };
        let board = Board::new(bounds);
        let target = board.handoff_target(3, 144).unwrap();
        let r = RECT { left, ..bounds };
        let w = (r.right - r.left) as u32;
        let mut publication = Publication::new("board", [w, 24], None).unwrap();
        let member = membership(&publication, "peer");
        let other = membership(&publication, "other");
        let receipt = || Receipt::issue(target, r, 1, 2000).unwrap();
        assert!(Candidate::confirm(
            &publication,
            &lease,
            ORIGIN,
            &member,
            receipt(),
            &board,
            1,
            5
        )
        .is_none());
        publication.allow_direct_viewer("peer".into()).unwrap();
        assert!(Candidate::confirm(
            &publication,
            &lease,
            ORIGIN,
            &other,
            receipt(),
            &board,
            1,
            5
        )
        .is_none());
        let start = || {
            Candidate::confirm(
                &publication,
                &lease,
                ORIGIN,
                &member,
                receipt(),
                &board,
                1,
                5,
            )
            .unwrap()
        };
        let mut c = start();
        let tile = Image {
            width: w,
            height: 24,
            pixels: [7, 20, 90, 255].repeat((w * 24) as usize).into(),
        };
        let mut decisions = vec![1; (w * 24) as usize];
        decisions[0] = 0;
        let protected = (10 * w + (18 - (left + 32)) as u32) as usize;
        decisions[protected] = 0;
        let policy = 1.try_into().unwrap();
        let mut frame = Frame::selected(
            member.identity(),
            1.try_into().unwrap(),
            2,
            target,
            r,
            &tile,
        );
        let stable = || Some((&member, target, policy, 2, 5));
        let mut receiver = MemoryReceiver::new(member.identity().clone(), "peer".into());
        let mut draw = |c: &mut Candidate, frame: &Frame| {
            receiver
                .receive(
                    c,
                    &board,
                    &board.ink.borrow().editor.document_stamp(),
                    frame,
                    Some(frame.coverage(&decisions, policy)),
                    stable,
                )
                .cloned()
        };
        {
            let mut ink = board.ink.borrow_mut();
            ink.select(toolbar::Action::Pen);
            ink.input(WM_LBUTTONDOWN, Point { x: 10., y: 10. }).unwrap();
            ink.input(WM_LBUTTONUP, Point { x: 22., y: 10. }).unwrap();
        }
        let out = draw(&mut c, &frame).unwrap();
        assert_eq!((out.width, out.height), (w, 24));
        assert_eq!(&out.pixels[..4], &[0, 0, 0, 255]);
        assert_eq!(
            &out.pixels[4 * protected..4 * protected + 4],
            &[0, 0, 0, 255],
            "stroke must not replace opaque concealment"
        );
        let i = ((10 * w + (16 - (left + 32)) as u32) * 4) as usize;
        assert_ne!(&out.pixels[i..i + 4], &tile.pixels[i..i + 4]);
        board.ink.borrow_mut().select(toolbar::Action::Clear);
        frame.sequence = 2.try_into().unwrap();
        let clear = draw(&mut c, &frame).unwrap();
        for (index, px) in clear.pixels.chunks_exact(4).enumerate() {
            assert_eq!(
                px,
                if decisions[index] == 0 {
                    &[0, 0, 0, 255]
                } else {
                    &[7, 20, 90, 255]
                }
            );
        }
        assert!(draw(&mut c, &frame).is_none(), "replay");
        let stamp = board.ink.borrow().editor.document_stamp();
        for fault in [
            "unknown",
            "other frame",
            "disconnect",
            "timeout",
            "other generation",
            "pause",
            "different mask value",
            "display changed",
            "source expired",
            "mask changed",
            "preconfirmation frame",
            "wrong receiver",
            "board changed",
        ] {
            let mut candidate = start();
            let unrelated = Frame { ..frame };
            let mut changed = Frame { ..frame };
            if fault == "other generation" {
                changed.target.generation += 1
            }
            if fault == "preconfirmation frame" {
                changed.captured = 0
            }
            let invalid = vec![2; decisions.len()];
            let mask = (fault != "unknown").then_some(Coverage {
                policy,
                frame: if fault == "other frame" {
                    &unrelated
                } else {
                    &changed
                },
                decisions: if fault == "different mask value" {
                    &invalid
                } else {
                    &decisions
                },
            });
            let mut calls = 0;
            let mut inbox = MemoryReceiver::new(
                member.identity().clone(),
                if fault == "wrong receiver" {
                    "other"
                } else {
                    "peer"
                }
                .into(),
            );
            let result = inbox.receive(&mut candidate, &board, &stamp, &changed, mask, || {
                calls += 1;
                match (fault, calls) {
                    ("disconnect", 2) => Some((&other, target, policy, 3, 5)),
                    ("timeout", 2) => Some((&member, target, policy, 2000, 5)),
                    ("mask changed", 2) => Some((&member, target, 2.try_into().unwrap(), 3, 5)),
                    ("board changed", 2) => {
                        board.ink.borrow_mut().select(toolbar::Action::Clear);
                        stable()
                    }
                    ("display changed", 2) => Some((
                        &member,
                        Target {
                            display: 7,
                            ..target
                        },
                        policy,
                        3,
                        5,
                    )),
                    ("source expired", 2) => Some((&member, target, policy, 3, 10000)),
                    ("pause", 2) => None,
                    _ => stable(),
                }
            });
            assert!(result.is_none(), "{fault}");
            assert!(inbox.latest.is_none(), "{fault}: stale image");
            assert!(draw(&mut candidate, &frame).is_none(), "revived {fault}");
        }
    }
}
