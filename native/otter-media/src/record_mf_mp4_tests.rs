//! Private, seekable COM memory streams or a disposable local file. No audio endpoint, WGC session,
//! clipboard, global input, user file or display is consulted by the fixture.
use super::*;
use windows::Storage::Streams::InMemoryRandomAccessStream;
#[test]
fn bounded_disk_sink_finalizes_movie_and_rejects_writes_past_quota() {
    use std::{
        fs::OpenOptions,
        io::{Read, Seek},
        os::windows::fs::OpenOptionsExt,
        path::Path,
    };
    use windows::Win32::{
        Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE, System::Com::CoCreateGuid,
    };
    unsafe {
        let _runtime = Runtime::start().unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let _dirs = crate::install_file_leases::directories(root, |_, _| Ok(())).unwrap();
        let path = root.join(format!("record-mf-{:?}.tmp", CoCreateGuid().unwrap()));
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(&path)
            .unwrap();
        {
            let s = disk::stream(&file, 64).unwrap();
            assert!(s.SetLength(65).is_err());
            s.Write(&[7; 64]).unwrap();
            assert!(s.Write(&[11]).is_err());
            assert_eq!(file.metadata().unwrap().len(), 64);
        }
        file.set_len(0).unwrap();
        let stop = AtomicBool::new(false);
        let enc = Mp4::on_disk(&file, 1 << 20, [63, 61], 30, &stop).unwrap();
        enc.frame(&[9, 14, 77, 255].repeat(63 * 61), &stop)
            .unwrap()
            .finish(&stop)
            .unwrap();
        file.rewind().unwrap();
        let mut data = vec![];
        file.read_to_end(&mut data).unwrap();
        let atoms = top_level_atoms(&data);
        assert!(atoms.contains(b"moov") && atoms.contains(b"mdat"));
        drop(file);
        assert!(!path.exists());
    }
}

unsafe fn private_stream() -> IMFByteStream {
    MFCreateMFByteStreamOnStreamEx(&InMemoryRandomAccessStream::new().unwrap()).unwrap()
}
pub(super) unsafe fn bytes(stream: &IMFByteStream, len: u64) -> Vec<u8> {
    assert!((1..1_000_000).contains(&len));
    stream.SetCurrentPosition(0).unwrap();
    let mut data = vec![0; len as usize];
    let mut read = 0;
    stream.Read(&mut data, &mut read).unwrap();
    assert_eq!(read as u64, len);
    data
}
fn top_level_atoms(mut movie: &[u8]) -> Vec<[u8; 4]> {
    let mut atoms = Vec::new();
    while !movie.is_empty() {
        let length = u32::from_be_bytes(movie[..4].try_into().unwrap()) as usize;
        assert!((8..=movie.len()).contains(&length));
        atoms.push(movie[4..8].try_into().unwrap());
        movie = &movie[length..];
    }
    atoms
}
#[test]
fn synthetic_odd_region_finalizes_seekable_silent_h264_movie() {
    unsafe {
        let _runtime = Runtime::start().unwrap();
        let stop = AtomicBool::new(false);
        for rate in [15, 30, 60] {
            let owner = InMemoryRandomAccessStream::new().unwrap();
            let dest = MFCreateMFByteStreamOnStreamEx(&owner.CloneStream().unwrap()).unwrap();
            let mut enc = Mp4::start(&dest, [63, 61], rate, &stop).unwrap();
            for frame in 0..5 {
                enc = enc
                    .frame(&[20, 40, frame * 30, 255].repeat(63 * 61), &stop)
                    .unwrap();
            }
            enc.finish(&stop).unwrap();
            let len = owner.Size().unwrap();
            let dest = MFCreateMFByteStreamOnStreamEx(&owner).unwrap();
            let data = bytes(&dest, len);
            let atoms = top_level_atoms(&data);
            assert_eq!(atoms[0], *b"ftyp");
            assert!(atoms.contains(b"moov") && atoms.contains(b"mdat"));
            dest.SetCurrentPosition(0).unwrap();
            let reader = MFCreateSourceReaderFromByteStream(&dest, None).unwrap();
            let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let media = reader.GetNativeMediaType(video, 0).unwrap();
            assert_eq!(media.GetGUID(&MF_MT_SUBTYPE).unwrap(), MFVideoFormat_H264);
            assert_eq!(media.GetUINT64(&MF_MT_FRAME_SIZE).unwrap(), (64 << 32) | 62);
            let ratio = media.GetUINT64(&MF_MT_FRAME_RATE).unwrap();
            assert_eq!(ratio >> 32, u64::from(rate) * (ratio as u32 as u64));
            assert_eq!(
                reader
                    .GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0)
                    .unwrap_err()
                    .code(),
                MF_E_INVALIDSTREAMNUMBER
            );
            let mut count = 0;
            let mut eof = false;
            for _ in 0..16 {
                let mut sample = None;
                let mut flags = 0;
                reader
                    .ReadSample(video, 0, None, Some(&mut flags), None, Some(&mut sample))
                    .unwrap();
                if sample.is_some() {
                    count += 1;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    eof = true;
                    break;
                }
                assert!(count <= 5);
            }
            assert_eq!(count, 5);
            assert!(eof);
        }
    }
}
#[test]
fn rejects_nonempty_target_partial_alpha_cancel_and_invalid_cadence() {
    unsafe {
        let _runtime = Runtime::start().unwrap();
        let stream = private_stream();
        let stop = AtomicBool::new(false);
        for (size, fps) in [([0, 64], 30), ([64, 64], 24), ([8192, 8192], 60)] {
            assert_eq!(
                Mp4::start(&stream, size, fps, &stop).err().unwrap().code(),
                E_INVALIDARG,
                "{size:?} at {fps} fps"
            );
            assert_eq!(stream.GetLength().unwrap(), 0);
        }
        let marker = [1u8, 2, 3];
        assert_eq!(stream.Write(&marker).unwrap(), 3);
        assert!(Mp4::start(&stream, [64, 64], 30, &stop).is_err());
        assert_eq!(bytes(&stream, 3), marker);
        let private = private_stream();
        let writer = Mp4::start(&private, [63, 63], 30, &stop).unwrap();
        let mut partial_alpha = [255; 63 * 63 * 4];
        partial_alpha[3] = 127;
        assert_eq!(
            writer.frame(&partial_alpha, &stop).err().unwrap().code(),
            E_INVALIDARG
        );
        let private = private_stream();
        let writer = Mp4::start(&private, [64, 64], 30, &stop)
            .unwrap()
            .frame(&vec![255; 64 * 64 * 4], &stop)
            .unwrap();
        stop.store(true, Ordering::Release);
        assert_eq!(writer.finish(&stop).unwrap_err().code(), E_ABORT);
        let empty = private_stream();
        assert_eq!(
            Mp4::start(&empty, [64, 64], 30, &stop)
                .err()
                .unwrap()
                .code(),
            E_ABORT
        );
        assert_eq!(empty.GetLength().unwrap(), 0);
    }
}
