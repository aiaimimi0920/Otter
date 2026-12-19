//! Stream one rect through PNG row filters into APNG chunks without frame-sized scratch.
use super::{Rect, PNG_SIGNATURE};
use std::{
    cell::Cell,
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
};

// At 5 GiB and <= 12,000 frames, full blocks plus one tail and fcTL per
// frame stay below the playback index's 96,000-chunk admission budget.
pub(super) const CHUNK: usize = 128 * 1024;

pub(super) fn compress(
    current: &[u8],
    canvas_w: u16,
    rect: Rect,
    stop: &AtomicBool,
    emit: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let width = usize::from(rect.width);
    let row_len = width * 3;
    // One RGB row here; png 0.18 streaming Fast uses three filter rows and
    // one output chunk. Its fdeflate compressor state is fixed-size.
    let _lease = crate::pixels::reserve(4 * row_len + CHUNK)
        .ok_or_else(|| io::Error::other("APNG compression budget"))?;
    let mut row = vec![0; row_len];
    let failure = Cell::new(None);
    let check = || {
        if let Some(error) = failure.take() {
            Err(error)
        } else if stop.load(Ordering::Acquire) {
            Err(io::Error::other("recording cancelled"))
        } else {
            Ok(())
        }
    };
    let mut sink = Idat {
        emit,
        failure: &failure,
        skip: PNG_SIGNATURE.len(),
        header: [0; 8],
        header_len: 0,
        remaining: 0,
        data: false,
        emitted: false,
    };
    let mut encoder = png::Encoder::new(
        &mut sink as &mut dyn Write,
        rect.width.into(),
        rect.height.into(),
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::Filter::Adaptive);
    let mut png = encoder.write_header().map_err(io::Error::other)?;
    let mut stream = png
        .stream_writer_with_size(CHUNK)
        .map_err(io::Error::other)?;
    for y in usize::from(rect.y)..usize::from(rect.y) + usize::from(rect.height) {
        check()?;
        let start = (y * usize::from(canvas_w) + usize::from(rect.x)) * 4;
        for (src, dst) in current[start..start + width * 4]
            .chunks_exact(4)
            .zip(row.chunks_exact_mut(3))
        {
            dst.copy_from_slice(&[src[2], src[1], src[0]]);
        }
        stream.write_all(&row)?;
    }
    stream.finish().map_err(io::Error::other)?;
    png.finish().map_err(io::Error::other)?;
    check()?;
    if !sink.emitted || sink.remaining != 0 || sink.skip != 0 || sink.header_len != 0 {
        return Err(io::Error::other("incomplete internal PNG stream"));
    }
    Ok(())
}

struct Idat<'a, F> {
    emit: F,
    failure: &'a Cell<Option<io::Error>>,
    skip: usize,
    header: [u8; 8],
    header_len: usize,
    remaining: usize,
    data: bool,
    emitted: bool,
}

impl<F: FnMut(&[u8]) -> io::Result<()>> Write for Idat<'_, F> {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        let len = bytes.len();
        while !bytes.is_empty() {
            if self.skip != 0 {
                let n = self.skip.min(bytes.len());
                bytes = &bytes[n..];
                self.skip -= n;
            } else if self.remaining != 0 {
                let n = self.remaining.min(bytes.len());
                if self.data {
                    // png's Fast compressor can panic on a sink error in its
                    // final flush. Latch the first error, then discard output.
                    if let Some(error) = self.failure.take() {
                        self.failure.set(Some(error));
                    } else if let Err(error) = (self.emit)(&bytes[..n]) {
                        self.failure.set(Some(error));
                    }
                    self.emitted = true;
                }
                bytes = &bytes[n..];
                self.remaining -= n;
                if self.remaining == 0 {
                    self.skip = 4; // original CRC; APNG writer computes its own
                }
            } else {
                let n = (8 - self.header_len).min(bytes.len());
                self.header[self.header_len..self.header_len + n].copy_from_slice(&bytes[..n]);
                bytes = &bytes[n..];
                self.header_len += n;
                if self.header_len == 8 {
                    self.remaining =
                        u32::from_be_bytes(self.header[..4].try_into().unwrap()) as usize;
                    self.data = &self.header[4..] == b"IDAT";
                    self.header_len = 0;
                    if self.remaining == 0 {
                        self.skip = 4;
                    }
                }
            }
        }
        Ok(len)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
