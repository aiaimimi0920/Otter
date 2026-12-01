//! Decode luma markers, not container FPS or hashes of lossy encoded samples.
//! A deterministic clock gives each real source frame one admission slot.
use super::*;
use std::time::Instant;

#[test]
fn thirty_distinct_synthetic_frames_survive_mp4_admission_and_decode() {
    const W: usize = 640;
    const H: usize = 360;
    let dir = Dir::new();
    let stop = AtomicBool::new(false);
    let origin = Instant::now();
    let mut source_time = std::time::Duration::ZERO;
    let mut submit_time = std::time::Duration::ZERO;
    let mut s = Session::start(&dir.0, [W as u16, H as u16], 30, 2000, 16 << 20, 0, &stop).unwrap();
    for id in 0..30_u64 {
        let tick = Instant::now();
        s = s
            .tick((id * 1000).div_ceil(30), || {
                let source = Instant::now();
                let mut frame = [32, 32, 32, 255].repeat(W * H);
                // Constant backgrounds make source IDs independently readable after H.264.
                for bit in 0..5 {
                    if id & (1 << bit) != 0 {
                        for row in frame.chunks_exact_mut(W * 4).take(48) {
                            row[bit * 64 * 4..(bit * 64 + 48) * 4].fill(255);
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
    assert_eq!(s.admitted_frames(), 30);
    let recording = s.finish(1000).unwrap();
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
        for _ in 0..64 {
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
                assert!(24 * stride + 280 < len as usize);
                let mut id = 0_u8;
                for bit in 0..5 {
                    if *data.add(24 * stride + bit * 64 + 24) > 128 {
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
        eprintln!("640x360 synthetic admitted=30 source={source_time:?} submit_excluding_source={:?} stage={staging:?} MP4 encode={encoded:?} decode={:?} decoded={ids:?} pts_hns={pts:?} end_hns={end}", submit_time - source_time, decoding.elapsed());
        assert_eq!(ids, (0..30).collect::<Vec<u8>>());
        assert_eq!(pts.len(), 30);
        assert!(pts
            .windows(2)
            .all(|p| (333_330..=333_340).contains(&(p[1] - p[0]))));
        assert!((end - 10_000_000_i64).abs() <= 10);
    }
}
