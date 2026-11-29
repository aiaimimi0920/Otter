//! Open the private MP4 as media data, not through an audio renderer. Read
//! timestamps AND decode the selected part of a two-tone synthetic signal.
use super::*;
use otter_runtime::record_session::audio::fixture::tones;
struct Runtime;
impl Runtime {
    unsafe fn new() -> Self {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        Self
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            MFShutdown().unwrap();
            CoUninitialize();
        }
    }
}
unsafe fn inspect(path: &Path, expected_ms: i64, hz: usize) {
    let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).unwrap();
    let a = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    assert_eq!(
        r.GetNativeMediaType(v, 0)
            .unwrap()
            .GetGUID(&MF_MT_SUBTYPE)
            .unwrap(),
        MFVideoFormat_H264
    );
    let native = r.GetNativeMediaType(a, 0).unwrap();
    assert_eq!(native.GetGUID(&MF_MT_SUBTYPE).unwrap(), MFAudioFormat_AAC);
    assert_eq!(
        native.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap(),
        48000
    );
    let pcm = MFCreateMediaType().unwrap();
    pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).unwrap();
    pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).unwrap();
    pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).unwrap();
    r.SetCurrentMediaType(a, None, &pcm).unwrap();
    let mut data = Vec::new();
    let mut durations = vec![];
    for stream in [a, v] {
        let mut first = None;
        let mut end = 0;
        for _ in 0..64 {
            let (mut flags, mut t, mut sample) = (0, 0, None);
            r.ReadSample(
                stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut t),
                Some(&mut sample),
            )
            .unwrap();
            if let Some(s) = sample {
                first.get_or_insert(t);
                end = t + s.GetSampleDuration().unwrap();
                if stream == a {
                    let b = s.ConvertToContiguousBuffer().unwrap();
                    let (mut p, mut n) = (std::ptr::null_mut(), 0);
                    b.Lock(&mut p, None, Some(&mut n)).unwrap();
                    data.extend(
                        std::slice::from_raw_parts(p, n as usize)
                            .chunks_exact(2)
                            .map(|v| i16::from_le_bytes([v[0], v[1]])),
                    );
                    b.Unlock().unwrap();
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        durations.push((first.unwrap(), end));
    }
    // AAC-LC has 1024-sample access units; container presentation and
    // decoder delay/padding are distinct from the exact PCM crop.
    let target = expected_ms * 10_000;
    let ((af, ae), (vf, ve)) = (durations[0], durations[1]);
    assert!(
        vf.abs() < 10_000 && (ve - target).abs() < 10_000,
        "video {durations:?}"
    );
    assert!(
        af.abs() <= 220_000 && (ae - target).abs() <= 440_000,
        "audio {durations:?}"
    );
    let middle = data.get(2400..4800).unwrap();
    let transitions = middle
        .windows(2)
        .filter(|p| (p[0] < 0) != (p[1] < 0))
        .count();
    eprintln!("synthetic trim={expected_ms}ms; audio_hns=({af},{ae}); video_hns=({vf},{ve}); crossings_in_50ms={transitions}");
    assert!(
        transitions.abs_diff(hz / 10) < 8,
        "tone {transitions}, expected {}",
        hz / 10
    );
}
#[test]
fn protected_audio_choice_reads_trimmed_aac_tone_and_rejects_image_formats_and_cancel() {
    unsafe {
        let _runtime = Runtime::new();
        let d = Dir::new();
        let stop = AtomicBool::new(false);
        let dirs = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
        let dir = dirs.last().unwrap();
        let source = || movie(&d, &stop).with_audio(Some(tones()));
        for (id, fmt, _) in FORMATS.into_iter().take(2) {
            assert!(click_with(id, &d, None, true).is_none());
            assert!(Staged::prepare_recording(dir, source(), Choice::full(fmt), &stop).is_err());
        }
        let c = click_with(22, &d, Some(["100", "250"]), true).unwrap();
        assert_eq!(c.range, Some([100, 250]));
        assert!(Staged::prepare_recording(dir, source(), c, &AtomicBool::new(true)).is_err());
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 0);
        Staged::prepare_recording(dir, source(), c, &stop)
            .unwrap()
            .commit_recording()
            .unwrap();
        let p = d.0.join("Recording.mp4");
        inspect(&p, 150, 1500);
        fs::remove_file(p).unwrap();
    }
}
