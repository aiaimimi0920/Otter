//! Real disk readers, pixel composition, and lease/cancellation behavior.
use super::*;
use crate::{anim_encoded::Disk, anim_frame_store::TRACE};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

struct TestFile(PathBuf);

impl TestFile {
    fn new(format: AnimFormat, bytes: &[u8]) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap();
        let path = root.join(format!(".otter-anim-test-{id:?}.{}", format.extension()));
        use std::io::Write;
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.write_all(bytes).unwrap();
        Self(path)
    }

    fn open(&self) -> File {
        File::open(&self.0).unwrap()
    }
}

impl Drop for TestFile {
    fn drop(&mut self) {
        let path = self.0.canonicalize().unwrap();
        assert_eq!(path.parent(), self.0.parent());
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn anim_disk_checkpoint_replay_matches_all_three_codecs_and_advances_from_tail() {
    for (format, bytes) in [
        (AnimFormat::Apng, apng(52)),
        (AnimFormat::Webp, webp(52)),
        (AnimFormat::Gif, gif(52)),
    ] {
        let file = TestFile::new(format, &bytes);
        let encoded = Encoded::disk(Disk::reopen(&file.open()).unwrap()).unwrap();
        TRACE.with_borrow_mut(|calls| *calls = Some(Vec::new()));
        let disk = Sequence::admit(encoded, format, &|| false, 0).unwrap();
        assert_eq!(TRACE.with_borrow_mut(|t| t.take().unwrap()), [0]);
        let direct = Sequence::decode(bytes.into_boxed_slice().into_vec().into(), &|| false)
            .unwrap()
            .unwrap();
        let (_, capacity, _) = disk.checkpoint_plan().unwrap();
        for (index, backwards, from) in [
            (1, false, Some(1)),
            (1 + capacity, false, Some(1 + capacity)),
            (1 + 2 * capacity, false, Some(1 + 2 * capacity)),
            (29, true, None),
        ] {
            TRACE.with_borrow_mut(|calls| *calls = Some(Vec::new()));
            let frames = disk.replay(index, backwards, &|| false).unwrap();
            let calls = TRACE.with_borrow_mut(|t| t.take().unwrap());
            if let Some(from) = from {
                assert_eq!(calls[0], from, "{format:?}/{index}: no prefix expansion");
            }
            assert!(frames.iter().any(|(i, _)| *i == index));
            for (i, frame) in frames {
                let expected = direct.frame(i).unwrap();
                assert_eq!(&*frame.pixels, &*expected.pixels, "{format:?}/{i}");
                assert_eq!(frame.delay_ms, expected.delay_ms, "{format:?}/{i}");
            }
            assert!(disk.budget.used() <= PIXEL_LIMIT);
        }
    }
}

#[test]
fn anim_disk_frame_index_supports_three_minutes_at_sixty_fps() {
    let count = 180 * 60;
    for (format, bytes) in [
        (AnimFormat::Apng, apng(count as u32)),
        (AnimFormat::Webp, webp(count)),
        (AnimFormat::Gif, gif(count)),
    ] {
        let file = TestFile::new(format, &bytes);
        let disk = Sequence::decode_file(file.open(), &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(disk.len(), count, "{format:?}");
        let mut control = otter_core::anim_playback_model::Controller::new(disk.len());
        control.index = count - 1;
        assert_eq!(control.step(1), 0);
        assert!(disk.frame(count - 1).is_some());
    }
}

#[test]
fn anim_disk_original_blocks_mutation_until_last_owner_and_is_cancellable() {
    let bytes = webp(52);
    let file = TestFile::new(AnimFormat::Webp, &bytes);
    let cancelled = Sequence::decode_file(file.open(), &|| true);
    assert_eq!(cancelled.err().unwrap().kind(), io::ErrorKind::Interrupted);
    let writer = || OpenOptions::new().write(true).open(&file.0);
    drop(writer().unwrap());
    let sequence = Sequence::decode_file(file.open(), &|| false)
        .unwrap()
        .unwrap();
    let original = sequence.original();
    assert!(original.is_disk_backed());
    drop(sequence);
    assert_eq!(writer().unwrap_err().raw_os_error(), Some(32));
    let mut copied = Vec::new();
    let error = original.write_to(&mut copied, &|| true).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert!(copied.is_empty());
    original.write_to(&mut copied, &|| false).unwrap();
    assert_eq!(copied, bytes);
    drop(original);
    drop(writer().unwrap());
}

#[test]
fn anim_disk_apng_rejects_bad_fdat_crc_when_the_frame_is_requested() {
    let mut bytes = apng(52);
    let mut at = 8;
    while at < bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        if &bytes[at + 4..at + 8] == b"fdAT" {
            bytes[at + 8 + len] ^= 1;
            break;
        }
        at += 12 + len;
    }
    let file = TestFile::new(AnimFormat::Apng, &bytes);
    let encoded = Encoded::disk(Disk::reopen(&file.open()).unwrap()).unwrap();
    let disk = Sequence::admit(encoded, AnimFormat::Apng, &|| false, 0).unwrap();
    assert_eq!(&*disk.first().pixels, &RED.repeat(2));
    assert!(disk.replay(1, false, &|| false).is_err());
}
