//! Open the private MP4 as media data, not through an audio renderer. Read
//! timestamps AND decode the selected part of a two-tone synthetic signal.
use super::*;
use otter_runtime::record_session::audio::fixture::tones;
pub(super) unsafe fn assert_half_source_estimate(h: HWND, bytes: u64) {
    let mut buf = [0u16; 256];
    let n = GetDlgItemTextW(h, 35, &mut buf);
    let expected = ui_text::format(
        "record-trim-info",
        &[
            ("selected", "00:00.1".into()),
            ("total", "00:00.3".into()),
            (
                "estimate",
                format!("{} KB", bytes.div_ceil(2 * 1024)).into(),
            ),
        ],
    );
    assert_eq!(String::from_utf16(&buf[..n as usize]).unwrap(), expected);
}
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
        for _ in 0..(expected_ms / 10 + 64) {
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
    let last = expected_ms as usize * 48;
    let tail = &data[last - 480..last];
    let crossings = tail.windows(2).filter(|p| (p[0] < 0) != (p[1] < 0)).count();
    assert!(crossings.abs_diff(hz / 50) < 5, "last 10 ms: {crossings}");
    eprintln!(
        "decoded_samples={} requested_samples={last} last_10ms_crossings={crossings}",
        data.len()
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
fn direct_loopback_muxes_sixty_five_seconds_with_pause_without_pcm_sidecar() {
    unsafe {
        let _runtime = Runtime::new();
        let d = Dir::new();
        let stop = AtomicBool::new(false);
        let (mut audio, time) = otter_runtime::record_session::audio::fixture::streaming_tone();
        let mut s = Session::loopback_mp4(&d.0, [64, 64], 256 << 20, 0, &stop).unwrap();
        let mut admitted = 0;
        for tick in 0..=3960u64 {
            let ms = (tick * 1000).div_ceil(60);
            time.set(ms);
            let paused = (1800..1860).contains(&tick);
            s = s.pause(ms, paused).unwrap();
            audio
                .update(ms * 10_000, &mut s, !paused && tick != 3960, &stop)
                .unwrap();
            if tick == 3960 {
                break;
            }
            let prev = s.admitted_frames();
            s = s
                .tick(ms, || Ok([tick as u8, 90, 70, 255].repeat(4096).into()))
                .unwrap();
            if s.admitted_frames() != prev {
                admitted += 1;
                audio.first_frame(s.elapsed_ms());
            }
        }
        // Both pause-boundary ticks may address the same admission slot.
        assert!((3899..=3900).contains(&admitted));
        assert!(audio.finish(&mut s).unwrap().is_none());
        let movie = s.finish(66_000).unwrap();
        assert!(movie.direct_mp4());
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 1);
        let dirs = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
        crate::export_image_autosave::archive_file::prepare_recording(
            dirs.last().unwrap(),
            movie,
            Choice::full(Format::Mp4),
            &stop,
        )
        .unwrap()
        .commit_recording()
        .unwrap();
        let file = d.0.join("Recording.mp4");
        inspect(&file, 65_000, 500);
        eprintln!(
            "active_ms=65000 admitted={admitted} PCM_window_bytes=192000 MP4_bytes={}",
            fs::metadata(&file).unwrap().len()
        );
        fs::remove_file(file).unwrap();
    }
}
#[test]
fn protected_audio_choice_reads_trimmed_aac_and_requires_explicit_silent_export() {
    unsafe {
        let _runtime = Runtime::new();
        let d = Dir::new();
        let stop = AtomicBool::new(false);
        let dirs = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
        let dir = dirs.last().unwrap();
        let source = || movie(&d, &stop).with_audio(Some(tones()));
        for (id, fmt) in FORMATS.into_iter().take(2) {
            let choice = click_with(id, &d, None, true).unwrap();
            assert_eq!(choice.format, fmt);
            assert!(choice.strip_audio);
            // Only an explicit UI confirmation may opt into stripping audio.
            assert!(
                crate::export_image_autosave::archive_file::prepare_recording(
                    dir,
                    source(),
                    Choice::full(fmt),
                    &stop
                )
                .is_err()
            );
            drop(
                crate::export_image_autosave::archive_file::prepare_recording(
                    dir,
                    source(),
                    choice,
                    &stop,
                )
                .unwrap(),
            );
        }
        let c = click_with(22, &d, Some(["100", "250"]), true).unwrap();
        assert_eq!(c.range, Some([100, 250]));
        assert!(
            crate::export_image_autosave::archive_file::prepare_recording(
                dir,
                source(),
                c,
                &AtomicBool::new(true)
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 0);
        crate::export_image_autosave::archive_file::prepare_recording(dir, source(), c, &stop)
            .unwrap()
            .commit_recording()
            .unwrap();
        let p = d.0.join("Recording.mp4");
        inspect(&p, 150, 1500);
        fs::remove_file(p).unwrap();
    }
}

#[test]
fn child_exit_before_publication_reclaims_all_three_encoded_files() {
    const KEY: &str = "OTTER_F11_UNPUBLISHED_FIXTURE";
    if let Ok(id) = std::env::var(KEY) {
        let guid = id.strip_prefix("record-export-").unwrap();
        assert_eq!(guid.len(), 36);
        assert!(guid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(id);
        let pins = crate::install_file_leases::directories(&path, |_, _| Ok(())).unwrap();
        let d = Dir(path, pins);
        let stop = AtomicBool::new(false);
        let mut prepared = Vec::new();
        for (_, fmt) in FORMATS {
            let m = movie(&d, &stop).with_audio((fmt == Format::Mp4).then(tones));
            prepared.push(
                crate::export_image_autosave::archive_file::prepare_recording(
                    d.1.last().unwrap(),
                    m,
                    Choice::full(fmt),
                    &stop,
                )
                .unwrap(),
            );
        }
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 3);
        std::process::exit(73); // no Rust drops, including the three staged handles
    }
    let d = Dir::new();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "record_entry::export_dialog::tests::audio::child_exit_before_publication_reclaims_all_three_encoded_files",
            "--nocapture",
        ])
        .env(KEY, d.0.file_name().unwrap()).output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(73),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_dir(&d.0).unwrap().count(), 0);
}
