//! Private disk extent. Ancestors stay leased, the leaf is freshly created,
//! unshared and delete-on-last-close, including on process termination.
use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows::Win32::{
    Storage::FileSystem::{FILE_ATTRIBUTE_TEMPORARY, FILE_FLAG_DELETE_ON_CLOSE},
    System::Com::CoCreateGuid,
};
pub(super) const MAX_BYTES: u64 = crate::record_webp::MAX_RECORD_BYTES;
pub struct Stage {
    pub(super) file: File,
    _dirs: Vec<File>,
    pos: u64,
    length: u64,
    quota: u64,
}
impl Stage {
    pub(super) fn create(directory: &Path, quota: u64) -> io::Result<Self> {
        if !(1..=MAX_BYTES).contains(&quota) {
            return Err(io::Error::other("invalid recording disk quota"));
        }
        let dirs = crate::install_file_leases::directories(directory, |_, _| Ok(()))?;
        let id = unsafe { CoCreateGuid() }.map_err(io::Error::other)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_ATTRIBUTE_TEMPORARY.0 | FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(directory.join(format!("otter-record-{id:?}.tmp")))?;
        Ok(Self {
            file,
            _dirs: dirs,
            pos: 0,
            length: 0,
            quota,
        })
    }
    pub(super) fn seal(mut self, fps: u32) -> io::Result<Recording> {
        self.flush()?;
        self.seek(SeekFrom::Start(0))?;
        Ok(Recording(self, fps, None, false, RecordingMeta::default()))
    }
    pub(super) fn seal_direct(mut self, fps: u32) -> io::Result<Recording> {
        self.length = self.file.metadata()?.len();
        if self.length == 0 || self.length > self.quota {
            return Err(io::Error::other("invalid finalized MP4 extent"));
        }
        let mut movie = self.seal(fps)?;
        movie.3 = true;
        Ok(movie)
    }
}
impl Write for Stage {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // Patching an existing header does not charge twice. Reject the whole
        // write before modifying disk if even one byte would exceed quota.
        if bytes.len() as u64 > self.quota - self.pos {
            return Err(io::Error::other("recording disk quota exceeded"));
        }
        let n = self.file.write(bytes)?;
        self.pos += n as u64;
        self.length = self.length.max(self.pos);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
impl Seek for Stage {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        // Disallow holes and preserve the cursor on rejected seeks.
        let next = match target {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.pos.checked_add_signed(n),
            SeekFrom::End(n) => self.length.checked_add_signed(n),
        }
        .filter(|&n| n <= self.length)
        .ok_or_else(|| io::Error::other("seek outside recording"))?;
        self.pos = self.file.seek(SeekFrom::Start(next))?;
        Ok(self.pos)
    }
}
#[derive(Default)]
struct RecordingMeta {
    auto_zoom_enabled: bool,
    cursor_hidden: bool,
    pointer_log: Option<otter_core::record_pointer_log::PointerLog>,
    webcam_overlay: Option<super::webcam_track::WebcamOverlayTrack>,
}

impl Read for Stage {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(dst)?;
        self.pos += n as u64;
        Ok(n)
    }
}
/// Read-only preview/export capability. No filename, writable handle or
/// reopen-by-path is exposed, and dropping it discards the staging artifact.
pub struct Recording(Stage, u32, Option<super::audio::Track>, bool, RecordingMeta);
impl Recording {
    pub fn direct_mp4(&self) -> bool {
        self.3
    }
    pub fn with_auto_zoom_meta(
        mut self,
        auto_zoom_enabled: bool,
        cursor_hidden: bool,
        pointer_log: Option<otter_core::record_pointer_log::PointerLog>,
        webcam_overlay: Option<super::webcam_track::WebcamOverlayTrack>,
    ) -> Self {
        self.4 = RecordingMeta {
            auto_zoom_enabled,
            cursor_hidden,
            pointer_log,
            webcam_overlay,
        };
        self
    }
    pub fn auto_zoom_enabled(&self) -> bool {
        self.4.auto_zoom_enabled
    }
    pub fn cursor_hidden(&self) -> bool {
        self.4.cursor_hidden
    }
    pub fn pointer_log(&self) -> Option<&otter_core::record_pointer_log::PointerLog> {
        self.4.pointer_log.as_ref()
    }
    pub fn take_pointer_log(&mut self) -> Option<otter_core::record_pointer_log::PointerLog> {
        self.4.pointer_log.take()
    }
    pub fn webcam_overlay(&mut self) -> Option<&mut super::webcam_track::WebcamOverlayTrack> {
        self.4.webcam_overlay.as_mut()
    }
    pub fn has_webcam_overlay(&self) -> bool {
        self.4
            .webcam_overlay
            .as_ref()
            .is_some_and(|t| !t.is_empty())
    }
    pub fn take_webcam_overlay(&mut self) -> Option<super::webcam_track::WebcamOverlayTrack> {
        self.4.webcam_overlay.take()
    }
    pub fn with_audio(mut self, track: Option<super::audio::Track>) -> Self {
        self.2 = track;
        self
    }
    pub fn has_audio(&self) -> bool {
        self.2.is_some()
    }
    pub fn take_audio(&mut self) -> Option<super::audio::Track> {
        self.2.take()
    }
    pub fn audio_waveform(&self) -> Option<[u8; super::audio::WAVEFORM_BUCKETS]> {
        self.2.as_ref().map(super::audio::Track::waveform)
    }
    pub fn fps(&self) -> u32 {
        self.1
    }
    pub fn encoded_len(&self) -> u64 {
        self.0.length
    }

    /// Preview and export share the same borrowed reader. Rewind the recording
    /// before reuse: the underlying cursor may be ahead of the decoder.
    pub fn buffered(&mut self) -> RecordingReader<'_> {
        RecordingReader(BufReader::new(self))
    }
}
impl Read for Recording {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let n = self.0.file.read(dst)?;
        self.0.pos += n as u64;
        Ok(n)
    }
}
impl Seek for Recording {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.0.seek(target)
    }
    fn stream_position(&mut self) -> io::Result<u64> {
        // After sealing, only this owner can advance the private file cursor.
        Ok(self.0.pos)
    }
}

/// WebP seeks to every ANMF chunk by absolute offset. BufReader::seek
/// discards read-ahead even when the next frame is already in the buffer.
pub struct RecordingReader<'a>(BufReader<&'a mut Recording>);
impl Read for RecordingReader<'_> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        self.0.read(dst)
    }
    fn read_exact(&mut self, dst: &mut [u8]) -> io::Result<()> {
        self.0.read_exact(dst)
    }
}
impl BufRead for RecordingReader<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.0.fill_buf()
    }
    fn consume(&mut self, n: usize) {
        self.0.consume(n);
    }
}
impl Seek for RecordingReader<'_> {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        if let SeekFrom::Start(at) = target {
            if at <= self.0.get_ref().encoded_len() {
                // Both positions fit i64 under the sealed recording quota.
                let delta = at as i64 - self.stream_position()? as i64;
                self.0.seek_relative(delta)?;
                return Ok(at);
            }
        }
        self.0.seek(target)
    }
    fn stream_position(&mut self) -> io::Result<u64> {
        self.0.stream_position()
    }
    fn seek_relative(&mut self, offset: i64) -> io::Result<()> {
        self.0.seek_relative(offset)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refused_extent_preserves_bytes_and_cursor_and_overwrite_is_not_charged_twice() {
        let dir = super::super::tests::Directory::new();
        let mut disk = Stage::create(&dir.0, 5).unwrap();
        disk.write_all(b"abc").unwrap();
        assert!(disk.seek(SeekFrom::Start(4)).is_err());
        assert!(disk.write_all(b"XYZ").is_err());
        assert_eq!(disk.stream_position().unwrap(), 3);
        disk.seek(SeekFrom::Current(-2)).unwrap();
        disk.write_all(b"BCde").unwrap();
        let mut preview = disk.seal(30).unwrap();
        let mut bytes = Vec::new();
        preview.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"aBCde");
        assert_eq!(preview.encoded_len(), 5);
        drop(preview);
        assert_eq!(dir.count(), 0);
    }

    #[test]
    fn absolute_frame_seeks_keep_buffered_bytes_and_reject_holes() {
        let dir = super::super::tests::Directory::new();
        let data: Vec<_> = (0..32768).map(|i| (i % 251) as u8).collect();
        let mut disk = Stage::create(&dir.0, data.len() as u64).unwrap();
        disk.write_all(&data).unwrap();
        let mut movie = disk.seal(30).unwrap();
        {
            let mut reader = movie.buffered();
            let filled = reader.fill_buf().unwrap().len();
            assert!(filled > 64);
            for at in [48, 16, 20] {
                assert_eq!(reader.seek(SeekFrom::Start(at)).unwrap(), at);
                assert_eq!(reader.0.buffer(), &data[at as usize..filled]);
                assert_eq!(reader.stream_position().unwrap(), at);
            }
            assert!(reader.seek(SeekFrom::Start(u64::MAX)).is_err());
            assert_eq!(reader.stream_position().unwrap(), 20);
            let mut bytes = [0; 8];
            reader.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, data[20..28]);
            reader.seek(SeekFrom::Start(30000)).unwrap();
            reader.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, data[30000..30008]);
            reader.seek(SeekFrom::End(-8)).unwrap();
            reader.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, data[data.len() - 8..]);
            assert_eq!(reader.read(&mut bytes).unwrap(), 0);
        }
        movie.rewind().unwrap();
        let mut restored = Vec::new();
        movie.read_to_end(&mut restored).unwrap();
        assert_eq!(restored, data);
    }
}
