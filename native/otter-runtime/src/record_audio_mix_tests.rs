use super::super::*;
use super::*;
use std::cell::Cell;

struct DummyDevice {
    packets: Vec<(u64, Vec<u8>)>,
    live: bool,
}

impl Device for DummyDevice {
    fn start(&mut self) -> io::Result<()> {
        self.live = true;
        Ok(())
    }
    fn stop(&mut self) -> io::Result<()> {
        self.live = false;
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
        for (stamp, bytes) in std::mem::take(&mut self.packets) {
            packet(stamp, &bytes)?;
        }
        Ok(())
    }
}

#[test]
fn opt_in_microphone_never_invokes_capture_factory_when_unchecked() {
    let mic_open_calls = Cell::new(0usize);
    let live = LiveMix::default();
    let res = open_sources_with(
        AudioSources {
            loopback: true,
            microphone: false,
        },
        live.clone(),
        |src| {
            if src == Source::Microphone {
                mic_open_calls.set(mic_open_calls.get() + 1);
            }
            Ok(Box::new(DummyDevice {
                packets: vec![],
                live: false,
            }))
        },
    )
    .unwrap();
    assert!(res.is_some());
    assert_eq!(mic_open_calls.get(), 0);

    let silent = open_sources_with(AudioSources::default(), live, |_| {
        mic_open_calls.set(mic_open_calls.get() + 1);
        panic!("silent sources must not open any endpoint");
    })
    .unwrap();
    assert!(silent.is_none());
    assert_eq!(mic_open_calls.get(), 0);
}

#[test]
fn single_track_passthrough_and_dual_track_soft_limiter_prevent_clipping() {
    for sample in [i16::MIN, -20_000, 0, 10_000, i16::MAX] {
        assert_eq!(mix_sample(sample, 0, false), sample);
        assert_eq!(mix_sample(0, sample, false), sample);
    }

    // Full-scale dual sine waves must stay within i16 bounds without wraparound.
    let mut sys = Vec::with_capacity(960);
    let mut mic = Vec::with_capacity(960);
    for i in 0..480 {
        let angle = (i as f32) * std::f32::consts::TAU / 48.0;
        let v = (angle.sin() * 32_767.0).round() as i16;
        sys.extend_from_slice(&v.to_le_bytes());
        mic.extend_from_slice(&v.to_le_bytes());
    }
    let mut dst = vec![0u8; 960];
    mix_slice(Some(&sys), Some(&mic), false, &mut dst);
    let peaks: Vec<i16> = dst
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert!(peaks.iter().all(|&s| (-32_767..=32_767).contains(&s)));
    assert!(peaks.iter().copied().max().unwrap() > 28_672);
    assert!(peaks.iter().copied().min().unwrap() < -28_672);
}

#[test]
fn mid_recording_mic_mute_zeroes_mic_and_vu_while_preserving_system_track() {
    let stop = AtomicBool::new(false);
    let live = LiveMix::default();
    let sys_pcm = 12_000i16.to_le_bytes().repeat(100 * 48);
    let mic = 20_000i16.to_le_bytes().repeat(100 * 48);
    // Two switches within the same queued packet, including a fractional-sample
    // mute. Neither backend may use the final gate for the entire tick.
    let start = 1_000_000;
    let mute = start + 100_100;
    let unmute = start + 700_100;
    let cutoff = 480;
    let reopen = 3_361;
    let sources = AudioSources {
        loopback: true,
        microphone: true,
    };
    let factory = |src| -> io::Result<Box<dyn Device>> {
        let pcm = match src {
            Source::Loopback => sys_pcm.clone(),
            Source::Microphone => mic.clone(),
            Source::Silent => unreachable!(),
        };
        Ok(Box::new(DummyDevice {
            packets: vec![(start, pcm)],
            live: false,
        }))
    };
    let mut cap = open_sources_with(sources, live.clone(), factory)
        .unwrap()
        .unwrap();
    let mut streaming =
        super::super::streaming::Loopback::open(sources, live.clone(), &mut factory.clone())
            .unwrap();
    cap.first_frame(0);
    streaming.first_frame(0);
    cap.update(start, 0, true, &stop).unwrap();
    streaming.update(start, 0, true, &stop, |_| Ok(())).unwrap();
    live.gate().set(true, Some(mute));
    assert_eq!(live.vu(), 0);
    live.gate().set(false, Some(unmute));
    cap.update(start + 1_000_000, 100, true, &stop).unwrap();
    assert!(live.vu() > 500);
    cap.update(start + 1_000_000, 100, false, &stop).unwrap();
    let track = cap.finish(100).unwrap();
    let mut streamed = Vec::new();
    streaming
        .update(start + 1_000_000, 100, false, &stop, |pcm| {
            streamed.extend_from_slice(pcm);
            Ok(())
        })
        .unwrap();
    let editable = track.slice(0, 100).unwrap();
    assert_eq!(editable, streamed);
    for (idx, pcm) in editable.chunks_exact(2).enumerate() {
        let actual = i16::from_le_bytes(pcm.try_into().unwrap());
        let expected = if (cutoff..reopen).contains(&idx) {
            12_000
        } else {
            mix_sample(12_000, 20_000, true)
        };
        assert_eq!(actual, expected, "sample {idx}");
    }
}

#[test]
fn missing_clock_and_evicted_gate_history_never_admit_uncertain_microphone_pcm() {
    let live = LiveMix::default();
    let mut gate = live.gate();
    let mut out = [0, 42];
    gate.set(true, None);
    assert!(!gate.copy_pcm(1_000, 0, &[0, 42], &mut out));
    gate.set(false, Some(20_000));
    assert!(!gate.copy_pcm(1_000, 0, &[0, 42], &mut out));
    for i in 1..=140 {
        gate.set(i % 2 == 1, Some(20_000 + i * 10_000));
    }
    assert!(!gate.copy_pcm(21_000, 0, &[0, 42], &mut out));
    assert_eq!(out, [0, 0]);
}

#[test]
fn microphone_only_masks_already_buffered_samples_before_both_outputs() {
    let stop = AtomicBool::new(false);
    let live = LiveMix::default();
    let epoch = 1_000_000;
    let sources = AudioSources::from_source(Source::Microphone);
    let factory = |_| -> io::Result<Box<dyn Device>> {
        Ok(Box::new(DummyDevice {
            packets: vec![(epoch, 7_000i16.to_le_bytes().repeat(48 * 20))],
            live: false,
        }))
    };
    let mut editable = open_sources_with(sources, live.clone(), factory)
        .unwrap()
        .unwrap();
    let mut direct =
        super::super::streaming::Loopback::open(sources, live.clone(), &mut factory.clone())
            .unwrap();
    editable.first_frame(0);
    direct.first_frame(0);
    for (qpc, elapsed) in [(epoch, 0), (epoch + 50_000, 5)] {
        editable.update(qpc, elapsed, true, &stop).unwrap();
        direct
            .update(qpc, elapsed, true, &stop, |_| unreachable!())
            .unwrap();
    }
    live.gate().set(true, Some(epoch + 60_000));
    live.gate().set(false, Some(epoch + 150_000));
    editable.update(epoch + 200_000, 20, false, &stop).unwrap();
    let track = editable.finish(20).unwrap();
    let mut stream = Vec::new();
    direct
        .update(epoch + 200_000, 20, false, &stop, |pcm| {
            stream.extend_from_slice(pcm);
            Ok(())
        })
        .unwrap();
    let pcm = track.slice(0, 20).unwrap();
    assert_eq!(pcm, stream);
    assert_eq!(&pcm[..6 * 96], 7_000i16.to_le_bytes().repeat(6 * 48));
    assert_eq!(&pcm[6 * 96..15 * 96], [0; 9 * 96]);
    assert_eq!(&pcm[15 * 96..], 7_000i16.to_le_bytes().repeat(5 * 48));
}
