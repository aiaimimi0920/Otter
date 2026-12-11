//! Prepare a bounded PNG from frozen display pixels without opening a destination.
use super::{
    image::Image, pin_palette_source::Source, pin_print_preview_paint::fit, pin_print_raster,
};
use crate::{
    byte_budget::Lease,
    loom_mcp_context_protocol as protocol,
    pixels::{self, Pixels},
};
use otter_core::{mcp_context_policy::MAX_PNG, print_page_plan::Rect};
use std::{
    io::{self, Write},
    sync::atomic::AtomicBool,
};
use windows::{
    core::{Error, Result},
    Win32::Foundation::{E_FAIL, E_OUTOFMEMORY},
};

pub(super) struct Frozen {
    pub png: Pixels,
    pub digest: String,
    pub dimensions: [u32; 2],
    pub preview: Image,
}
impl Frozen {
    pub(super) fn capture(source: Source, stop: &AtomicBool) -> Result<Self> {
        Self::encode(&source.compose(stop)?, stop)
    }
    fn encode(image: &Image, stop: &AtomicBool) -> Result<Self> {
        let mut output = Bounded::new()?;
        let png_error = |_: png::EncodingError| Error::from(E_FAIL);
        {
            let mut encoder = png::Encoder::new(&mut output, image.width, image.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            let mut writer = encoder.write_header().map_err(png_error)?;
            let mut stream = writer.stream_writer().map_err(png_error)?;
            let row_bytes = image.width as usize * 4;
            let (mut row, _budget) = super::pin_palette_source::buffer(row_bytes)?;
            for input in image.pixels.chunks_exact(row_bytes) {
                super::pin_palette_source::cancelled(stop)?;
                for (out, px) in row.chunks_exact_mut(4).zip(input.chunks_exact(4)) {
                    let a = px[3];
                    if a == 255 {
                        out.copy_from_slice(&[px[2], px[1], px[0], 255]);
                    } else if a == 0 {
                        out.fill(0);
                    } else {
                        let a32 = u32::from(a);
                        let unpremultiply =
                            |p| ((u32::from(p) * 255 + a32 / 2) / a32).min(255) as u8;
                        out.copy_from_slice(&[
                            unpremultiply(px[2]),
                            unpremultiply(px[1]),
                            unpremultiply(px[0]),
                            a,
                        ]);
                    }
                }
                stream.write_all(&row).map_err(|_| Error::from(E_FAIL))?;
            }
            stream.finish().map_err(png_error)?;
            writer.finish().map_err(png_error)?;
        }
        super::pin_palette_source::cancelled(stop)?;
        let dimensions = [image.width, image.height];
        let [w, h] = fit(dimensions, [520, 400]);
        let preview = pin_print_raster::sample(
            image,
            Rect {
                x: 0,
                y: 0,
                w: image.width,
                h: image.height,
            },
            w,
            h,
            false,
            stop,
        )?;
        let digest = protocol::digest(&output.bytes);
        let png = Pixels::from_reserved(output.bytes, output.lease);
        Ok(Self {
            png,
            digest,
            dimensions,
            preview,
        })
    }
}

struct Bounded {
    bytes: Vec<u8>,
    lease: Lease,
}
impl Bounded {
    fn new() -> Result<Self> {
        Ok(Self {
            bytes: Vec::new(),
            lease: pixels::reserve(0).ok_or_else(|| Error::from(E_OUTOFMEMORY))?,
        })
    }
}
impl Write for Bounded {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        let len = self.bytes.len().saturating_add(input.len());
        if len > MAX_PNG {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "Visual PNG exceeds the wire limit",
            ));
        }
        if len > self.bytes.capacity() {
            let reserve = len
                .max(self.bytes.capacity().saturating_mul(2))
                .clamp(4096, MAX_PNG);
            if !self.lease.grow_to(reserve) {
                return Err(io::Error::from(io::ErrorKind::OutOfMemory));
            }
            self.bytes
                .try_reserve_exact(reserve - self.bytes.len())
                .map_err(io::Error::other)?;
            if !self.lease.grow_to(self.bytes.capacity()) {
                return Err(io::Error::from(io::ErrorKind::OutOfMemory));
            }
        }
        self.bytes.extend_from_slice(input);
        Ok(input.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-loom",
        feature = "test-save"
    )
))]
#[path = "loom_mcp_context_protocol_and_redaction_tests.rs"]
mod tests;
