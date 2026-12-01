//! Synthetic endpoint on an injected QPC timeline; never consult a device.
use super::*;
use std::{cell::Cell, rc::Rc};
struct Synth {
    epoch: u32,
    emitted: bool,
    live: Rc<Cell<bool>>,
}
impl Drop for Synth {
    fn drop(&mut self) {
        self.live.set(false);
    }
}
impl Device for Synth {
    fn start(&mut self) -> io::Result<()> {
        assert!(!self.live.replace(true));
        self.epoch += 1;
        self.emitted = false;
        Ok(())
    }
    fn stop(&mut self) -> io::Result<()> {
        assert!(self.live.replace(false));
        Ok(())
    }
    fn reset(&mut self) -> io::Result<()> {
        assert!(!self.live.get());
        Ok(())
    }
    fn drain(
        &mut self,
        packet: &mut dyn FnMut(u64, &[u8]) -> io::Result<()>,
        _: &AtomicBool,
    ) -> io::Result<()> {
        if !self.emitted {
            let (stamp, period) = if self.epoch == 1 {
                (1_000_000, 96)
            } else {
                (8_000_000, 32)
            };
            // Overlong packet deliberately straddles the eventual stop edge.
            let tone: Vec<_> = (0..14400)
                .flat_map(|i| {
                    let v = if i % period < period / 2 {
                        10_000i16
                    } else {
                        -10_000
                    };
                    v.to_le_bytes()
                })
                .collect();
            packet(stamp, &tone)?;
            self.emitted = true;
        }
        Ok(())
    }
}
fn synth(live: Rc<Cell<bool>>) -> io::Result<Box<dyn Device>> {
    Ok(Box::new(Synth {
        epoch: 0,
        emitted: false,
        live,
    }))
}
/// Timed 500 Hz packets. The caller advances the synthetic device clock;
/// the actual worker-facing Input consumes them without opening an endpoint.
pub fn streaming_tone() -> (Input, Rc<Cell<u64>>) {
    struct Tone {
        now: Rc<Cell<u64>>,
        pos: u64,
    }
    impl Device for Tone {
        fn start(&mut self) -> io::Result<()> {
            self.pos = self.now.get();
            Ok(())
        }
        fn stop(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn reset(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn drain(
            &mut self,
            packet: &mut dyn FnMut(u64, &[u8]) -> io::Result<()>,
            _: &AtomicBool,
        ) -> io::Result<()> {
            let end = self.now.get();
            let count = (end - self.pos) * 48;
            assert!(count <= 48_000);
            if count > 0 {
                let bytes: Vec<_> = (self.pos * 48..end * 48)
                    .flat_map(|i| (if i % 96 < 48 { 10_000i16 } else { -10_000 }).to_le_bytes())
                    .collect();
                packet(self.pos * 10_000, &bytes)?;
                self.pos = end;
            }
            Ok(())
        }
    }
    let now = Rc::new(Cell::new(0));
    (
        Input::Direct(streaming::Loopback::new(Box::new(Tone {
            now: now.clone(),
            pos: 0,
        }))),
        now,
    )
}
/// 100ms at 500 Hz, a 600ms wall-clock pause, then 200ms at 1500 Hz.
pub fn tones() -> Track {
    let stop = AtomicBool::new(false);
    let live = Rc::new(Cell::new(false));
    let mut c = open_with(Source::Loopback, |s| {
        assert_eq!(s, Source::Loopback);
        synth(live.clone())
    })
    .unwrap()
    .unwrap();
    c.update(1_000_000, 0, true, &stop).unwrap();
    c.first_frame(0);
    c.update(1_500_000, 50, true, &stop).unwrap();
    c.update(2_000_000, 100, false, &stop).unwrap();
    assert!(!live.get());
    c.update(7_000_000, 100, false, &stop).unwrap();
    c.update(8_000_000, 100, true, &stop).unwrap();
    c.update(10_000_000, 300, false, &stop).unwrap();
    c.finish(300).unwrap()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silent_grant_never_opens_and_selected_device_failure_never_falls_back() {
        assert!(
            Input::with_device(Source::Silent, true, |_| panic!("silent direct activation"))
                .unwrap()
                .is_none()
        );
        assert!(Input::with_device(Source::Microphone, true, |_| panic!(
            "microphone activation"
        ))
        .is_err());
        assert_eq!(
            Input::with_device(Source::Loopback, true, |s| {
                assert_eq!(s, Source::Loopback);
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            })
            .err()
            .unwrap()
            .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(
            open_with(Source::default(), |_| panic!("silent activation"))
                .unwrap()
                .is_none()
        );
        for selected in [Source::Microphone, Source::Loopback] {
            let n = Cell::new(0);
            assert!(open_with(selected, |s| {
                assert_eq!(s, selected);
                n.set(n.get() + 1);
                Err(io::Error::other("synthetic denial"))
            })
            .is_err());
            assert_eq!(n.get(), 1);
        }
    }
    #[test]
    fn paused_packet_tail_is_erased_and_cancel_drops_fake_device() {
        let t = tones();
        let at = |ms: u32, index: usize| {
            i16::from_le_bytes(
                t.slice(ms, ms + 1).unwrap()[index * 2..index * 2 + 2]
                    .try_into()
                    .unwrap(),
            )
        };
        assert_eq!((at(0, 18usize), at(100, 18usize)), (10_000, -10_000));
        assert!(t.slice(299, 301).is_err());
        let live = Rc::new(Cell::new(false));
        let stop = AtomicBool::new(false);
        let mut c = open_with(Source::Microphone, |s| {
            assert_eq!(s, Source::Microphone);
            synth(live.clone())
        })
        .unwrap()
        .unwrap();
        c.update(0, 0, true, &stop).unwrap();
        assert!(live.get());
        stop.store(true, Ordering::Release);
        assert!(c.update(5, 0, false, &stop).is_err());
        drop(c);
        assert!(!live.get());
    }
}
