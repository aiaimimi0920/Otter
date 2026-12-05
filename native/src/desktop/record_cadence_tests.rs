//! Decode luma markers, not container FPS or hashes of lossy encoded samples.
//! A deterministic clock gives each real source frame one admission slot.
use super::*;
use std::time::Instant;
// Query only this isolated test process. Includes the test harness and MF,
// not the driver's VRAM or memory owned by any other process.
fn peak_working_set() -> usize {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        faults: u32,
        peak_ws: usize,
        rest: [usize; 7],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn K32GetProcessMemoryInfo(
            process: windows::Win32::Foundation::HANDLE,
            counters: *mut Counters,
            cb: u32,
        ) -> i32;
    }
    let cb = std::mem::size_of::<Counters>() as u32;
    let mut c = Counters {
        cb,
        ..Default::default()
    };
    assert_ne!(
        unsafe {
            K32GetProcessMemoryInfo(
                windows::Win32::System::Threading::GetCurrentProcess(),
                &mut c,
                cb,
            )
        },
        0
    );
    c.peak_ws
}

#[test]
fn thirty_distinct_synthetic_frames_survive_mp4_admission_and_decode() {
    measure::<640, 360>(30, 30, 48, 5, false, false);
}
#[test]
fn long_silent_60hz_distinct_frames_survive_staging_and_mp4_decode() {
    measure::<192, 96>(60, 3660, 12, 12, false, false);
}
#[test]
fn direct_mp4_sixty_seconds_decodes_each_source_id_and_timestamp() {
    measure::<640, 360>(60, 3600, 32, 12, true, true);
}
/// Manual throughput probe: includes synthetic generation, admission and MF,
/// but not WGC readback. Do not equate exact decoded IDs with zero lost slots.
#[test]
#[ignore = "one-minute wall-clock 1080p synthetic pressure measurement"]
fn direct_mp4_1080p_wall_clock_preserves_admitted_ids_and_pts() {
    measure::<1920, 1080>(60, 3600, 64, 12, true, true);
}
#[test]
fn direct_mp4_three_minutes_decodes_each_source_id_and_timestamp() {
    measure::<128, 64>(60, 10_800, 8, 16, false, true);
}
#[test]
fn direct_mp4_cancel_discards_private_stage_and_refuses_translucent_source() {
    let dir = Dir::new();
    for cancel in [true, false] {
        let stop = AtomicBool::new(false);
        let frame = || [40, 60, 80, 255].repeat(64 * 64).into();
        let s = Session::direct_mp4(&dir.0, [64, 64], 1 << 20, 0, &stop)
            .unwrap()
            .tick(0, || Ok(frame()))
            .unwrap()
            .tick(17, || Ok(frame()))
            .unwrap();
        if cancel {
            stop.store(true, Ordering::Release);
            assert!(s.finish(33).is_err());
        } else {
            assert!(s
                .tick(34, || Ok([80, 60, 40, 0].repeat(64 * 64).into()))
                .is_err());
        }
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
    }
}
#[test]
fn wall_clock_source_reports_missed_slots_without_replaying_them() {
    measure::<640, 360>(60, 360, 32, 9, true, false);
}
#[test]
fn high_change_full_frame_reports_real_cadence_and_enforces_disk_quota() {
    measure::<640, 360>(60, 120, 32, 9, true, true);
    let dir = Dir::new();
    let stop = AtomicBool::new(false);
    let mut s = Session::start(&dir.0, [640, 360], 60, 60_000, 256 << 10, 0, &stop).unwrap();
    let mut rejected = false;
    let mut seed = 0x1234_5678_9abc_def0_u64;
    for slot in 0..300u64 {
        let mut frame = vec![255u8; 640 * 360 * 4];
        for px in frame.chunks_exact_mut(4) {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            px[0] = (seed >> 24) as u8;
            px[1] = (seed >> 32) as u8;
            px[2] = (seed >> 40) as u8;
        }
        match s.tick(slot * 17, || Ok(frame.into())) {
            Ok(next) => s = next,
            Err(error) => {
                assert_eq!(error.to_string(), "WebP output quota exceeded");
                rejected = true;
                break;
            }
        }
    }
    assert!(
        rejected,
        "high-noise stream must fail closed on 256 KiB staging quota"
    );
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
}
fn measure<const W: usize, const H: usize>(
    fps: u32,
    frames: u32,
    block: usize,
    bits: usize,
    paced: bool,
    full_motion: bool,
) {
    let dir = Dir::new();
    let stop = AtomicBool::new(false);
    let origin = Instant::now();
    let mut source_time = std::time::Duration::ZERO;
    let mut submit_time = std::time::Duration::ZERO;
    let timer = otter_runtime::record_session::wait_timer::WaitTimer::new();
    let ms = frames * 1000 / fps;
    let direct = full_motion && frames >= 3600;
    let mut s = if direct {
        Session::direct_mp4(
            &dir.0,
            [W as u16, H as u16],
            otter_runtime::record_webp::MAX_RECORD_BYTES,
            0,
            &stop,
        )
    } else {
        Session::start(
            &dir.0,
            [W as u16, H as u16],
            fps,
            ms.into(),
            if full_motion { 32 << 20 } else { 16 << 20 },
            0,
            &stop,
        )
    }
    .unwrap();
    let mut admitted = Vec::new();
    let clock = Instant::now();
    let mut next = 0;
    while next < frames {
        let mut t = (next * 1000).div_ceil(fps);
        if paced && next != 0 {
            let deadline = clock + std::time::Duration::from_millis(t.into());
            timer.wait(deadline.saturating_duration_since(Instant::now()));
            t = clock.elapsed().as_millis() as u32;
        }
        let id = (t * fps) / 1000;
        if id >= frames {
            break;
        }
        next = id + 1;
        let tick = Instant::now();
        s = s
            .tick(t.into(), || {
                admitted.push((id, t));
                let source = Instant::now();
                let mut frame = if full_motion {
                    let mut buf = Vec::with_capacity(W * H * 4);
                    for y in 0..H {
                        let c = ((y + id as usize * 7) % 180) as u8 + 20;
                        buf.extend_from_slice(&[c, c.wrapping_add(15), 96, 255].repeat(W));
                    }
                    buf
                } else {
                    [32, 32, 32, 255].repeat(W * H)
                };
                // Constant backgrounds make source IDs independently readable after H.264.
                for bit in 0..bits {
                    let v = if id & (1 << bit) != 0 { 255 } else { 32 };
                    for row in frame.chunks_exact_mut(W * 4).take(block) {
                        for px in row[bit * block * 4..(bit + 1) * block * 4].chunks_exact_mut(4) {
                            px.copy_from_slice(&[v, v, v, 255]);
                        }
                    }
                }
                let frame = frame.into();
                source_time += source.elapsed();
                Ok(frame)
            })
            .unwrap();
        submit_time += tick.elapsed();
    }
    assert_eq!(s.admitted_frames() as usize, admitted.len());
    assert!(admitted.len() >= 2, "need a sequence to measure cadence");
    if !paced {
        assert_eq!(admitted.len(), frames as usize);
    }
    let recording = s.finish(ms.into()).unwrap();
    assert_eq!(recording.direct_mp4(), direct);
    let stage_bytes = recording.encoded_len();
    let capture_peak = peak_working_set();
    let staging = origin.elapsed();
    let out = dir.0.join("silent.mp4");
    let mut file = fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&out)
        .unwrap();
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    let _apt = Apartment;
    let encoding = Instant::now();
    crate::desktop::record_entry::codec::encode(
        recording,
        &mut file,
        Choice::full(Format::Mp4),
        &stop,
    )
    .unwrap();
    let encoded = encoding.elapsed();
    let bytes = file.metadata().unwrap().len();
    if direct {
        assert_eq!(stage_bytes, bytes);
        eprintln!("direct MP4: peak_process_working_set={capture_peak} bytes; encoded_stage_and_output={} bytes; average_bitrate={} bps",stage_bytes+bytes,bytes*8000/u64::from(ms));
    }
    drop(file);
    let decoding = Instant::now();
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(out.as_os_str()), None).unwrap();
        let track = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let output = MFCreateMediaType().unwrap();
        output
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .unwrap();
        output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).unwrap();
        reader.SetCurrentMediaType(track, None, &output).unwrap();
        let stride = reader
            .GetCurrentMediaType(track)
            .unwrap()
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .unwrap_or(W as u32) as usize;
        let mut ids = Vec::new();
        let mut pts = Vec::new();
        let mut end = 0;
        for _ in 0..frames + 32 {
            let (mut sample, mut flags, mut time) = (None, 0, 0);
            reader
                .ReadSample(
                    track,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )
                .unwrap();
            if let Some(sample) = sample {
                let buf = sample.ConvertToContiguousBuffer().unwrap();
                let mut data = std::ptr::null_mut();
                let mut len = 0;
                buf.Lock(&mut data, None, Some(&mut len)).unwrap();
                assert!(block / 2 * stride + bits * block < len as usize);
                let mut id = 0_u32;
                for bit in 0..bits {
                    if *data.add(block / 2 * stride + bit * block + block / 2) > 128 {
                        id |= 1 << bit;
                    }
                }
                buf.Unlock().unwrap();
                ids.push(id);
                pts.push(time);
                end = time + sample.GetSampleDuration().unwrap();
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        drop(reader);
        MFShutdown().unwrap();
        fs::remove_file(out).unwrap();
        eprintln!("{W}x{H} synthetic {fps}Hz paced={paced} admitted={} missed_slots={} decoded={} source={source_time:?} submit_excluding_source={:?} stage={staging:?} stage_bytes={stage_bytes} MP4 encode={encoded:?} bytes={bytes} decode={:?} end_hns={end}", admitted.len(), frames as usize - admitted.len(), ids.len(), submit_time - source_time, decoding.elapsed());
        assert_eq!(ids, admitted.iter().map(|&(id, _)| id).collect::<Vec<_>>());
        for (time, &(_, ms)) in pts.iter().zip(&admitted) {
            assert!(
                (*time - i64::from(ms) * 10_000).abs() <= 10,
                "{time} vs {ms} ms"
            );
        }
        assert!((end - i64::from(ms) * 10_000).abs() <= 10);
    }
}
