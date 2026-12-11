//! Row-streaming lossless premultiplied-BGRA <-> RGBA PNG codec for capture history originals.
//! Operates under the shared `Pixels` memory budget without requiring COM/WIC thread apartments.
use crate::image_decode::Image;
use std::io::{self, Write};

// Incompressible captures may be slightly larger than their raster.
pub(super) const MAX_ORIGINAL_BYTES: usize = 257 * 1024 * 1024;
const MAX_DECODED_BYTES: usize = 256 * 1024 * 1024;

struct PngOutput {
    bytes: Vec<u8>,
    lease: crate::byte_budget::Lease,
}

impl Write for PngOutput {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let next = self
            .bytes
            .len()
            .checked_add(data.len())
            .filter(|&n| n <= MAX_ORIGINAL_BYTES)
            .ok_or_else(|| io::Error::other("History original exceeds encoded size limit"))?;
        if next > self.bytes.capacity() {
            let capacity = next
                .max(self.bytes.capacity().saturating_mul(2))
                .min(MAX_ORIGINAL_BYTES);
            if !self.lease.grow_to(capacity) {
                return Err(io::Error::other(
                    "History original encoding budget exhausted",
                ));
            }
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(io::Error::other)?;
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn encode_png(image: &Image) -> Result<crate::pixels::Pixels, String> {
    if crate::viewport::checked_image_bytes(image.width, image.height)
        .filter(|&n| n != 0 && n <= MAX_DECODED_BYTES)
        != Some(image.pixels.len())
    {
        return Err("Invalid history original dimensions".into());
    }
    let row_len = (image.width as usize) * 4;
    let _row_lease = crate::pixels::reserve(row_len).ok_or("History row budget exhausted")?;
    let mut row = vec![0u8; row_len];
    let mut out = PngOutput {
        bytes: Vec::new(),
        lease: crate::pixels::reserve(1).ok_or("History original budget exhausted")?,
    };
    {
        let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        let mut stream = writer.stream_writer().map_err(|e| e.to_string())?;
        for src_row in image.pixels.chunks_exact(row_len) {
            for (src, dst) in src_row.chunks_exact(4).zip(row.chunks_exact_mut(4)) {
                unpremultiply_bgra_to_rgba(src, dst);
            }
            stream.write_all(&row).map_err(|e| e.to_string())?;
        }
        stream.finish().map_err(|e| e.to_string())?;
    }
    Ok(crate::pixels::Pixels::from_reserved(out.bytes, out.lease))
}

fn unpremultiply_bgra_to_rgba(src: &[u8], dst: &mut [u8]) {
    let a = src[3];
    if a == 255 {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = 255;
    } else if a == 0 {
        dst.fill(0);
    } else {
        let alpha = u32::from(a);
        dst[0] = ((u32::from(src[2]) * 255 + alpha / 2) / alpha).min(255) as u8;
        dst[1] = ((u32::from(src[1]) * 255 + alpha / 2) / alpha).min(255) as u8;
        dst[2] = ((u32::from(src[0]) * 255 + alpha / 2) / alpha).min(255) as u8;
        dst[3] = a;
    }
}

/// Convert a compact `<= 256 px` premultiplied-BGRA thumbnail into straight-alpha BGRA for OLE drag previews.
pub(crate) fn straight_bgra_preview(image: &Image) -> Result<crate::pixels::Pixels, String> {
    let total = crate::viewport::checked_image_bytes(image.width, image.height)
        .filter(|&n| n == image.pixels.len() && n > 0)
        .ok_or("Invalid history drag preview dimensions")?;
    let lease =
        crate::pixels::reserve(total).ok_or("History drag preview pixel budget exhausted")?;
    let mut out = vec![0u8; total];
    for (src, dst) in image.pixels.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3];
        if a == 255 || a == 0 {
            dst.copy_from_slice(src);
        } else {
            let alpha = u32::from(a);
            dst[0] = ((u32::from(src[0]) * 255 + alpha / 2) / alpha).min(255) as u8;
            dst[1] = ((u32::from(src[1]) * 255 + alpha / 2) / alpha).min(255) as u8;
            dst[2] = ((u32::from(src[2]) * 255 + alpha / 2) / alpha).min(255) as u8;
            dst[3] = a;
        }
    }
    Ok(crate::pixels::Pixels::from_reserved(out, lease))
}

pub(crate) fn decode_png(bytes: &[u8]) -> Result<Image, String> {
    if bytes.is_empty() || bytes.len() > MAX_ORIGINAL_BYTES {
        return Err("History original PNG exceeds input budget".into());
    }
    let mut decoder = png::Decoder::new_with_limits(
        io::Cursor::new(bytes),
        png::Limits {
            bytes: MAX_DECODED_BYTES,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let (width, height) = (reader.info().width, reader.info().height);
    let total = crate::viewport::checked_image_bytes(width, height)
        .filter(|&n| n > 0 && n <= MAX_DECODED_BYTES)
        .ok_or("History original dimensions exceed budget")?;
    let (color, depth) = reader.output_color_type();
    if depth != png::BitDepth::Eight || !matches!(color, png::ColorType::Rgba | png::ColorType::Rgb)
    {
        return Err("Unsupported history original color format".into());
    }
    let lease = crate::pixels::reserve(total).ok_or("History decode pixel budget exhausted")?;
    let mut pixels = vec![0u8; total];
    let dst_row_len = (width as usize) * 4;
    for dst_row in pixels.chunks_exact_mut(dst_row_len) {
        let src = reader
            .next_row()
            .map_err(|e| e.to_string())?
            .ok_or("Truncated history original PNG")?
            .data();
        decode_row(color, src, dst_row);
    }
    Ok(Image {
        width,
        height,
        pixels: crate::pixels::Pixels::from_reserved(pixels, lease),
    })
}

fn decode_row(color: png::ColorType, src: &[u8], dst_row: &mut [u8]) {
    if color == png::ColorType::Rgba {
        for (s, d) in src.chunks_exact(4).zip(dst_row.chunks_exact_mut(4)) {
            let a = s[3];
            if a == 255 {
                d.copy_from_slice(&[s[2], s[1], s[0], 255]);
            } else if a == 0 {
                d.fill(0);
            } else {
                let a32 = u32::from(a);
                d[0] = ((u32::from(s[2]) * a32 + 127) / 255) as u8;
                d[1] = ((u32::from(s[1]) * a32 + 127) / 255) as u8;
                d[2] = ((u32::from(s[0]) * a32 + 127) / 255) as u8;
                d[3] = a;
            }
        }
    } else {
        for (s, d) in src.chunks_exact(3).zip(dst_row.chunks_exact_mut(4)) {
            d.copy_from_slice(&[s[2], s[1], s[0], 255]);
        }
    }
}
