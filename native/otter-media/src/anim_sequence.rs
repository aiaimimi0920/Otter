//! Encoded ownership and frame admission. Every retained/externally cloned raster carries both leases.
use crate::anim_container_sniff::{sniff_animated, AnimFormat};
use crate::anim_encoded::Encoded;
pub use crate::anim_encoded::Original;
use crate::anim_frame_store::{Source, Store};
pub(crate) use otter_core::anim_playback_model::MAX_FRAMES;
use otter_core::{
    byte_budget::Budget,
    pixels::{self, Pixels},
};
use std::{io, sync::Arc};

#[cfg(test)]
#[path = "anim_sequence_tests.rs"]
mod tests;

#[cfg(test)]
#[test]
fn anim_encoded_limit_admits_256_mib_but_rejects_one_more_byte() {
    assert!(check_encoded_size(256 << 20).is_ok());
    let error = check_encoded_size((256 << 20) + 1).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(error.to_string(), "Encoded animation exceeds 256 MiB");
}

// Keep a single encoded source below the general clipboard-image ceiling and
// leave half of the shared 512 MiB pool available to decoded rasters and other work.
pub const ENCODED_LIMIT: usize = 256 << 20;
const DIRECT_LIMIT: usize = 48 << 20;
pub(crate) const PIXEL_LIMIT: usize = 64 << 20;

pub fn check_encoded_size(bytes: u64) -> io::Result<()> {
    if bytes > ENCODED_LIMIT as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Encoded animation exceeds {} MiB", ENCODED_LIMIT >> 20),
        ));
    }
    Ok(())
}

pub(crate) fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(crate) fn check_cancel(stop: &dyn Fn() -> bool) -> io::Result<()> {
    if stop() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Animation decode cancelled",
        ))
    } else {
        Ok(())
    }
}

#[derive(Clone)]
pub struct Frame {
    pub pixels: Pixels,
    pub delay_ms: u32,
}

pub(crate) struct RasterBudget(Arc<Budget>);

impl RasterBudget {
    pub(crate) fn used(&self) -> usize {
        self.0.used()
    }
    pub(crate) fn scratch(
        &self,
        bytes: usize,
    ) -> io::Result<(pixels_lease::Lease, pixels_lease::Lease)> {
        let exhausted = || io::Error::other("Animation working raster budget exhausted");
        let local = self.0.reserve(bytes).ok_or_else(exhausted)?;
        let global = pixels::reserve(bytes).ok_or_else(exhausted)?;
        Ok((global, local))
    }

    pub(crate) fn raster(
        &self,
        bytes: usize,
        fill: impl FnOnce(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<Pixels> {
        let (global, local) = self.scratch(bytes)?;
        let mut out = vec![0; bytes];
        fill(&mut out)?;
        Ok(Pixels::from_owner_reserved(out, global, Some(local)))
    }
}

use otter_core::byte_budget as pixels_lease;

pub(crate) fn frame_bytes([w, h]: [u32; 2]) -> io::Result<usize> {
    if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) || w * h > 3840 * 2160 {
        return Err(invalid("Animation canvas exceeds dimensions"));
    }
    Ok((w * h * 4) as usize)
}

pub(crate) trait Decoder {
    fn size(&self) -> [u32; 2];
    fn count(&self) -> usize;
    fn canvas(&self) -> &Pixels;
    fn restore(&mut self, index: usize, canvas: &Pixels);
    fn skip_independent(&mut self, from: usize, _start: usize) -> usize {
        from
    }
    fn next(&mut self, keep: bool, stop: &dyn Fn() -> bool) -> io::Result<Option<Frame>>;
}

pub struct Sequence {
    original: Original,
    size: [u32; 2],
    count: usize,
    store: Store,
    budget: RasterBudget,
    source: Source,
}

impl Sequence {
    /// Strictly admit a true animation; callers preserve the ordinary decoder for `None`.
    pub fn decode(original: Pixels, stop: &dyn Fn() -> bool) -> io::Result<Option<Self>> {
        Self::decode_with_limit(original, stop, DIRECT_LIMIT)
    }

    #[cfg(windows)]
    pub fn decode_file(file: std::fs::File, stop: &dyn Fn() -> bool) -> io::Result<Option<Self>> {
        use crate::{anim_encoded::Disk, anim_stream_probe::format};
        check_cancel(stop)?;
        Disk::regular(&file)?;
        let candidate = format(&mut &file, stop)?;
        check_cancel(stop)?;
        let Some(candidate) = candidate else {
            return Ok(None);
        };
        let stable = Disk::reopen(&file)?;
        if format(&mut &stable, stop)? != Some(candidate) {
            check_cancel(stop)?;
            return Err(invalid("Animation changed before acquiring the file lease"));
        }
        Self::admit(Encoded::disk(stable)?, candidate, stop, DIRECT_LIMIT).map(Some)
    }

    fn decode_with_limit(
        original: Pixels,
        stop: &dyn Fn() -> bool,
        direct: usize,
    ) -> io::Result<Option<Self>> {
        check_cancel(stop)?;
        let Some(format) = sniff_animated(&original) else {
            return Ok(None);
        };
        Self::admit(Encoded::memory(original)?, format, stop, direct).map(Some)
    }

    fn admit(
        original: Encoded,
        format: AnimFormat,
        stop: &dyn Fn() -> bool,
        direct: usize,
    ) -> io::Result<Self> {
        let budget = RasterBudget(Budget::new(PIXEL_LIMIT));
        let source = Source::new(format, &original, stop)?;
        let mut reader = source.decoder(&original, &budget)?;
        let size = reader.size();
        frame_bytes(size)?;
        let count = reader.count();
        if !(2..=MAX_FRAMES).contains(&count) {
            return Err(invalid("Animation frame count exceeds admission"));
        }
        let store = Store::build(reader.as_mut(), &budget, direct, original.is_disk(), stop)?;
        drop(reader);
        Ok(Self {
            original: Original(original, format),
            size,
            count,
            store,
            budget,
            source,
        })
    }

    pub fn original(&self) -> Original {
        self.original.clone()
    }
    pub fn format(&self) -> AnimFormat {
        self.original.format()
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    pub fn first(&self) -> Frame {
        self.frame(0).expect("admitted initial frame")
    }
    pub fn frame(&self, index: usize) -> Option<Frame> {
        self.store.frame(index)
    }
    /// Actual (K, maximum window length, nonzero checkpoint count), not a latency promise.
    pub fn checkpoint_plan(&self) -> Option<(usize, usize, usize)> {
        self.store.plan()
    }

    /// Rebuild one generation off-thread. The caller drops its previous generation before asking.
    /// Restore the nearest post-disposal canvas and decode only its indexed successor interval.
    pub fn replay(
        &self,
        index: usize,
        backwards: bool,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Vec<(usize, Frame)>> {
        check_cancel(stop)?;
        if let Some(frame) = self.frame(index) {
            return Ok(vec![(index, frame)]);
        }
        if index >= self.count {
            return Err(invalid("Animation frame index is out of bounds"));
        }
        let mut decoder = self.source.decoder(&self.original.0, &self.budget)?;
        self.store
            .replay(decoder.as_mut(), &self.budget, index, backwards, stop)
    }
}
