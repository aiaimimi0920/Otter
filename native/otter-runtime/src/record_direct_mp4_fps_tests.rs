use super::*;
use std::io::Read;
use windows::{
    core::HSTRING,
    Win32::{Media::MediaFoundation::*, System::Com::*},
};

struct MfGuard;
impl MfGuard {
    unsafe fn new() -> Self {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        Self
    }
}
impl Drop for MfGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

#[test]
fn direct_mp4_30fps_dual_track_audio_decodes_aligned_h264_and_aac() {
    let dir = super::tests::Directory::new();
    let stop = AtomicBool::new(false);
    let live = audio::LiveMix::default();
    let (mut input, clock) = audio::fixture::streaming_dual_tones(live);
    let mut s =
        Session::direct_mp4_with_fps(&dir.0, [64, 64], 30, 8 << 20, 0, &stop, true).unwrap();

    for tick in 0..=45u64 {
        let ms = (tick * 1000).div_ceil(30);
        clock.set(ms);
        s = s.pause(ms, false).unwrap();
        input.update(ms * 10_000, &mut s, tick < 45, &stop).unwrap();
        if tick == 45 {
            break;
        }
        let prev = s.admitted_frames();
        s = s
            .tick(ms, || {
                Ok([(tick * 5) as u8, 80, 120, 255].repeat(4096).into())
            })
            .unwrap();
        if s.admitted_frames() != prev {
            input.first_frame(s.elapsed_ms());
        }
    }
    assert!(input.finish(&mut s).unwrap().is_none());
    let mut recording = s.finish(1500).unwrap();
    assert!(recording.direct_mp4());

    let out = dir.0.join("direct30.mp4");
    let mut bytes = Vec::new();
    recording.read_to_end(&mut bytes).unwrap();
    std::fs::write(&out, &bytes).unwrap();
    drop(recording);

    unsafe {
        let _mf = MfGuard::new();
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(out.as_os_str()), None).unwrap();
        let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let a = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let vt = reader.GetNativeMediaType(v, 0).unwrap();
        assert_eq!(vt.GetGUID(&MF_MT_SUBTYPE).unwrap(), MFVideoFormat_H264);
        let rate = vt.GetUINT64(&MF_MT_FRAME_RATE).unwrap();
        assert_eq!(rate >> 32, 30 * (rate as u32 as u64));
        let at = reader.GetNativeMediaType(a, 0).unwrap();
        assert_eq!(at.GetGUID(&MF_MT_SUBTYPE).unwrap(), MFAudioFormat_AAC);
        assert_eq!(
            at.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap(),
            48_000
        );
        let mut ends = [0i64; 2];
        for (idx, stream) in [v, a].into_iter().enumerate() {
            for _ in 0..256 {
                let (mut flags, mut t, mut s) = (0, 0, None);
                reader
                    .ReadSample(
                        stream,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut t),
                        Some(&mut s),
                    )
                    .unwrap();
                if let Some(sample) = s {
                    ends[idx] = t + sample.GetSampleDuration().unwrap();
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
        }
        assert!(
            (ends[0] - 15_000_000).abs() <= 500_000,
            "video end={}",
            ends[0]
        );
        assert!((ends[0] - ends[1]).abs() <= 600_000, "av skew={ends:?}");
        drop(reader);
    }
    std::fs::remove_file(out).unwrap();
}

#[test]
fn direct_mp4_cadence_admits_supported_presets_and_rejects_other_rates() {
    let dir = super::tests::Directory::new();
    let stop = AtomicBool::new(false);
    for fps in [15, 30, 60] {
        for audio in [false, true] {
            let session =
                Session::direct_mp4_with_fps(&dir.0, [64, 64], fps, 8 << 20, 0, &stop, audio);
            assert!(session.is_ok(), "fps {fps}, audio {audio}");
        }
    }
    for fps in [0, 24, 120] {
        assert!(
            Session::direct_mp4_with_fps(&dir.0, [64, 64], fps, 8 << 20, 0, &stop, false).is_err()
        );
    }
}
