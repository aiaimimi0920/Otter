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
    let mic_1 = 20_000i16.to_le_bytes().repeat(50 * 48);
    let mic_2 = 20_000i16.to_le_bytes().repeat(50 * 48);

    let mut cap = open_sources_with(
        AudioSources {
            loopback: true,
            microphone: true,
        },
        live.clone(),
        |src| {
            let packets = match src {
                Source::Loopback => vec![(1_000_000, sys_pcm.clone())],
                Source::Microphone => vec![(1_000_000, mic_1.clone())],
                Source::Silent => unreachable!(),
            };
            Ok(Box::new(DummyDevice {
                packets,
                live: false,
            }))
        },
    )
    .unwrap()
    .unwrap();

    cap.first_frame(0);
    cap.update(1_000_000, 0, true, &stop).unwrap();
    cap.update(1_500_000, 50, true, &stop).unwrap();
    assert!(live.vu() > 500);

    // Mute mid-recording: VU clears immediately and second half passes system 1.0x.
    live.set_mic_muted(true);
    assert_eq!(live.vu(), 0);
    cap.update(2_000_000, 100, false, &stop).unwrap();
    let track = cap.finish(100).unwrap();
    let first_half = i16::from_le_bytes(track.slice(10, 11).unwrap()[..2].try_into().unwrap());
    let second_half = i16::from_le_bytes(track.slice(70, 71).unwrap()[..2].try_into().unwrap());
    assert!(first_half > 20_000, "mixed sys+mic expected: {first_half}");
    assert_eq!(second_half, 12_000, "muted tail must keep 1.0x sys");
    let wf = track.waveform();
    assert_eq!(wf.len(), WAVEFORM_BUCKETS);
    assert!(wf[0] > 0);
    drop(mic_2);
}
