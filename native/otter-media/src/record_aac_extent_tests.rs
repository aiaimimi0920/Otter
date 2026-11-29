//! Compare the finalized native AAC packet timeline with decoded PCM. No
//! endpoint, file, display, or renderer is involved in either reader.
use super::*;
use windows::Storage::Streams::InMemoryRandomAccessStream;

unsafe fn synthetic(ms: u32, delta: i32) -> Result<InMemoryRandomAccessStream> {
    let stop = AtomicBool::new(false);
    let memory = InMemoryRandomAccessStream::new()?;
    let dest = MFCreateMFByteStreamOnStreamEx(&memory.CloneStream()?)?;
    let mut writer = Mp4::configured(&dest, [64, 64], 30, &stop, true)?;
    let target = (ms * 48) as i32 + delta;
    let mut sent = 0;
    let frame = [5, 13, 61, 255].repeat(4096);
    for tick in 0..(ms * 30).div_ceil(1000) {
        writer = writer.frame_until(&frame, &stop, i64::from(ms) * 10_000)?;
        let last = if tick + 1 == (ms * 30).div_ceil(1000) {
            target
        } else {
            (tick as i32 + 1) * 1600
        };
        let pcm: Vec<_> = (sent..last)
            .flat_map(|i| {
                // Distinct tone at the end, not an all-silent tail.
                let period = if i >= target - 2400 { 32 } else { 96 };
                (if i % period < period / 2 {
                    10000i16
                } else {
                    -10000
                })
                .to_le_bytes()
            })
            .collect();
        writer.pcm(&pcm, &stop)?;
        sent = last;
    }
    writer.finish(&stop)?;
    Ok(memory)
}

unsafe fn inspect(
    memory: &InMemoryRandomAccessStream,
    decode: bool,
) -> (usize, i64, i64, Vec<i16>) {
    let stream = MFCreateMFByteStreamOnStreamEx(&memory.CloneStream().unwrap()).unwrap();
    stream.SetCurrentPosition(0).unwrap();
    let r = MFCreateSourceReaderFromByteStream(&stream, None).unwrap();
    let a = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    assert_eq!(
        r.GetNativeMediaType(a, 0)
            .unwrap()
            .GetGUID(&MF_MT_SUBTYPE)
            .unwrap(),
        MFAudioFormat_AAC
    );
    if decode {
        let pcm = MFCreateMediaType().unwrap();
        pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).unwrap();
        pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).unwrap();
        pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).unwrap();
        r.SetCurrentMediaType(a, None, &pcm).unwrap();
        let t = r.GetCurrentMediaType(a).unwrap();
        assert_eq!(t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap(), 48000);
        assert_eq!(t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap(), 1);
    }
    let (mut first, mut end, mut count, mut data) = (None, 0, 0, Vec::new());
    for _ in 0..128 {
        let (mut flags, mut time, mut sample) = (0, 0, None);
        r.ReadSample(
            a,
            0,
            None,
            Some(&mut flags),
            Some(&mut time),
            Some(&mut sample),
        )
        .unwrap();
        if let Some(s) = sample {
            first.get_or_insert(time);
            end = time + s.GetSampleDuration().unwrap();
            count += 1;
            if decode {
                let buf = s.ConvertToContiguousBuffer().unwrap();
                let (mut p, mut n) = (std::ptr::null_mut(), 0);
                buf.Lock(&mut p, None, Some(&mut n)).unwrap();
                data.extend(
                    std::slice::from_raw_parts(p, n as usize)
                        .chunks_exact(2)
                        .map(|b| i16::from_le_bytes([b[0], b[1]])),
                );
                buf.Unlock().unwrap();
            }
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return (count, first.unwrap(), end, data);
        }
    }
    panic!("synthetic reader never reached EOF");
}

#[test]
fn short_and_normal_aac_report_packet_and_decoded_extents_without_losing_tail() {
    unsafe {
        let _runtime = Runtime::start().unwrap();
        for ms in [150, 1000] {
            let movie = synthetic(ms, 0).unwrap();
            let (packets, first, end, _) = inspect(&movie, false);
            let (_, start, decoded_end, pcm) = inspect(&movie, true);
            let input = ms as usize * 48;
            let tail = &pcm[input - 480..input];
            let crossings = tail.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
            eprintln!("ms={ms} pcm_in={input} packets={packets} packet_hns=[{first},{end}) pcm_out={} decoded_hns=[{start},{decoded_end}) tail_crossings={crossings}", pcm.len());
            assert!(crossings.abs_diff(30) <= 4);
            assert!((input..input + 2048).contains(&pcm.len()));
            assert!(packets >= input.div_ceil(1024));
            // Optional diagnostic payload is generated above, never captured.
            if std::env::var_os("OTTER_PRINT_SYNTHETIC_AAC_HEX").is_some() {
                let stream = MFCreateMFByteStreamOnStreamEx(&movie).unwrap();
                let data = super::tests::bytes(&stream, movie.Size().unwrap());
                println!(
                    "synthetic_{ms}={}",
                    data.iter().map(|b| format!("{b:02x}")).collect::<String>()
                );
            }
        }
    }
}

#[test]
fn finalization_rejects_even_one_missing_or_extra_pcm_sample() {
    unsafe {
        let _runtime = Runtime::start().unwrap();
        for delta in [-1, 1] {
            assert_eq!(synthetic(150, delta).unwrap_err().code(), E_INVALIDARG);
        }
    }
}
