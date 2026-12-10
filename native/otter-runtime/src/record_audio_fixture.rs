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
            let mut straddling = (-12_345i16).to_le_bytes().to_vec();
            straddling.extend(tone);
            packet(stamp - 1, &straddling)?;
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
        Input::Direct(
            streaming::Loopback::new(Box::new(Tone {
                now: now.clone(),
                pos: 0,
            }))
            .unwrap(),
        ),
        now,
    )
}
/// Dual-track 500 Hz system + 1000 Hz mic streaming fixture without opening any device.
pub fn streaming_dual_tones(live: LiveMix) -> (Input, Rc<Cell<u64>>) {
    struct DualTone {
        now: Rc<Cell<u64>>,
        pos: u64,
        period: u64,
        amp: i16,
    }
    impl Device for DualTone {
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
            if count > 0 {
                let p = self.period;
                let a = self.amp;
                let bytes: Vec<_> = (self.pos * 48..end * 48)
                    .flat_map(|i| (if i % p < p / 2 { a } else { -a }).to_le_bytes())
                    .collect();
                packet(self.pos * 10_000, &bytes)?;
                self.pos = end;
            }
            Ok(())
        }
    }
    let now = Rc::new(Cell::new(0));
    let n1 = now.clone();
    let n2 = now.clone();
    let input = Input::with_sources(
        AudioSources {
            loopback: true,
            microphone: true,
        },
        true,
        live,
        move |s| {
            let (period, amp, clock) = match s {
                Source::Loopback => (96, 14_000, n1.clone()),
                Source::Microphone => (48, 12_000, n2.clone()),
                Source::Silent => unreachable!(),
            };
            Ok(Box::new(DualTone {
                now: clock,
                pos: 0,
                period,
                amp,
            }))
        },
    )
    .unwrap()
    .unwrap();
    (input, now)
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

pub fn sine_track(segments: &[(u32, f32)]) -> Track {
    struct Sine(Vec<u8>, bool);
    impl Device for Sine {
        fn start(&mut self) -> io::Result<()> {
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
            if !std::mem::replace(&mut self.1, true) {
                packet(1_000_000, &self.0)?;
            }
            Ok(())
        }
    }
    let total_ms: u32 = segments.iter().map(|&(ms, _)| ms).sum();
    let mut pcm = Vec::with_capacity(total_ms as usize * BYTES_MS);
    for &(ms, hz) in segments {
        for i in 0..(ms as usize * 48) {
            let s = ((2.0 * std::f32::consts::PI * hz * i as f32 / 48_000.0).sin() * 16_000.0)
                .round() as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
        }
    }
    let stop = AtomicBool::new(false);
    let mut c = open_with(Source::Loopback, |_| Ok(Box::new(Sine(pcm, false))))
        .unwrap()
        .unwrap();
    c.update(1_000_000, 0, true, &stop).unwrap();
    c.first_frame(0);
    c.update(
        1_000_000 + u64::from(total_ms) * 10_000,
        u64::from(total_ms),
        false,
        &stop,
    )
    .unwrap();
    c.finish(u64::from(total_ms)).unwrap()
}
#[cfg(test)]
#[path = "record_audio_fixture_tests.rs"]
mod tests;
