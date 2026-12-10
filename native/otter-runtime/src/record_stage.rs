//! Private disk extent. Ancestors stay leased, the leaf is freshly created,
//! unshared and delete-on-last-close, including on process termination.
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows::Win32::{
    Storage::FileSystem::{FILE_ATTRIBUTE_TEMPORARY, FILE_FLAG_DELETE_ON_CLOSE},
    System::Com::CoCreateGuid,
};
pub(super) const MAX_BYTES: u64 = crate::record_webp::MAX_RECORD_BYTES;
pub(super) struct Stage {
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
        Ok(Recording(self, fps, None, false))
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
/// Read-only preview/export capability. No filename, writable handle or
/// reopen-by-path is exposed, and dropping it discards the staging artifact.
pub struct Recording(Stage, u32, Option<super::audio::Track>, bool);
impl Recording {
    pub fn direct_mp4(&self) -> bool {
        self.3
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
}
