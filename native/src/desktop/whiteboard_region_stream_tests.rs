//! Exercise the modal timer's actual scheduler, readback worker and local preview
//! with an independent ordinary Live cursor. No display, audio or transport.
use super::*;
use crate::{capture_wgc::live::region_frame::SyntheticRegion, live_frames::Source};
use std::time::{Duration, Instant};

struct Fixture {
    bounds: RECT,
    region: SyntheticRegion,
    source: Source<Texture>,
    ordinary: crate::live_frames::Consumer<Texture>,
    board: Board,
}
impl Fixture {
    fn new() -> Self {
        let bounds = RECT {
            left: -96,
            top: 0,
            right: 0,
            bottom: 128,
        };
        let source = Source::new();
        let ordinary = source.subscribe().unwrap();
        let mut region = SyntheticRegion::new(bounds);
        let tile = region.sample(texture(3), 1);
        let panel = Panel::new(tile.region_capture().unwrap().clone());
        panel.stream.borrow_mut().source = Some(ordinary.observe());
        source.publish(tile).unwrap();
        let mut board = Board::new(bounds);
        board.region = Some(panel);
        Self {
            bounds,
            region,
            source,
            ordinary,
            board,
        }
    }
    fn panel(&self) -> &Panel {
        self.board.region.as_ref().unwrap()
    }
    fn confirm(&self, time: i64) {
        let p = self.panel();
        p.begin(&self.board);
        p.pointer(&self.board, WM_LBUTTONDOWN, WPARAM(1), 5, 5);
        p.pointer(&self.board, WM_LBUTTONUP, WPARAM(0), 16, 16);
        p.presented();
        p.confirm(&self.board, Some(time));
    }
    fn publish(&mut self, time: i64, value: u8) {
        self.source
            .publish(self.region.sample(texture(value), time))
            .unwrap();
    }
    fn tick(&self, now: u64) -> bool {
        self.panel().stream.borrow_mut().tick(&self.board, now)
    }
    fn pixels(&self) -> Option<([u8; 4], [u8; 4])> {
        let stream = self.panel().stream.borrow();
        let preview = stream.preview()?;
        let pixel = |x: usize| {
            preview.pixels[(8 * 96 + x) * 4..(8 * 96 + x) * 4 + 4]
                .try_into()
                .unwrap()
        };
        Some((pixel(8), pixel(50)))
    }
    fn settle(&self, now: u64, value: u8) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            assert!(self.tick(now));
            if self.pixels() == Some(([0, 0, 0, 255], [value, 12, 30, 255])) {
                break;
            }
            assert!(Instant::now() < deadline, "no redacted preview of {value}");
            std::thread::yield_now();
        }
    }
}
fn texture(value: u8) -> Texture {
    crate::live_relay_source_runtime::test_texture::texture([96, 128], [value, 12, 30, 255])
}
#[test]
fn region_board_stream_coalesces_burst_and_retires_output_on_revoke_reselect_and_stop() {
    let mut f = Fixture::new();
    assert!(f.tick(0));
    assert!(f.panel().stream.borrow().worker.is_none());
    f.confirm(2);
    f.publish(3, 30);
    f.settle(0, 30);
    f.publish(4, 40);
    assert!(f.tick(50));
    f.publish(5, 50);
    assert!(f.tick(99));
    assert_eq!(
        f.panel()
            .stream
            .borrow()
            .last
            .as_ref()
            .unwrap()
            .captured_100ns(),
        3
    );
    f.settle(100, 50);
    let delivery = f.ordinary.try_next().unwrap().unwrap();
    assert_eq!((delivery.frame.sequence, delivery.skipped), (4, 3));
    f.publish(6, 60);
    assert!(f.tick(200));
    assert!(f.panel().stream.borrow().pending.is_some());
    f.panel().revoke();
    assert!(f.pixels().is_none());
    f.confirm(7);
    assert!(f.tick(300));
    assert!(f.pixels().is_none());
    f.publish(8, 80);
    f.settle(400, 80);
    f.publish(9, 90);
    assert!(f.tick(500));
    f.region = SyntheticRegion::new(f.bounds);
    f.publish(10, 100);
    assert!(!f.tick(501));
    assert!(f.panel().stream.borrow().pending.is_none() && f.pixels().is_none());
    drop(f);

    let mut f = Fixture::new();
    f.confirm(2);
    f.publish(3, 90);
    // The previous sheet may be retiring its only worker; admission retries
    // without joining it on the UI. Advance only the injected scheduling clock.
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut now = 0;
    while f.pixels().is_none() {
        assert!(Instant::now() < deadline);
        assert!(f.tick(now));
        now += 100;
        std::thread::yield_now();
    }
    f.publish(4, 100);
    assert!(f.tick(now));
    f.source.close();
    assert!(!f.tick(now + 1));
    assert!(f.pixels().is_none() && f.panel().stream.borrow().pending.is_none());
}
