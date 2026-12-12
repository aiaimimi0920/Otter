//! Prepare only flat PBGRA selections. Never copy RGB behind transparent pixels
//! or let the mask carry color, text chunks, or hidden image data.
use super::*;
use base64::{engine::general_purpose::STANDARD, write::EncoderWriter};
use std::io::{self, Write};

// Count compressed bytes before Base64 padding. No partial asset is published:
// failure drops the whole zeroizing request before the final authorization check.
struct PngSink<W> {
    encoded: W,
    remaining: Option<usize>,
}

impl<W: Write> Write for PngSink<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        // A chunk can be flushed from a compressor's Drop. Latch failures
        // even if its caller cannot propagate the error from that final flush.
        let left = self
            .remaining
            .take()
            .and_then(|n| n.checked_sub(data.len()))
            .ok_or(io::ErrorKind::WriteZero)?;
        self.encoded.write_all(data)?;
        self.remaining = Some(left);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.encoded.flush()
    }
}

pub(super) fn request_id() -> Result<String> {
    let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(|_| Fault::Failed)?;
    Ok(uuid::Uuid::from_fields(id.data1, id.data2, id.data3, &id.data4).to_string())
}

pub(super) struct Wire {
    pub bytes: Zeroizing<Vec<u8>>,
    _lease: crate::byte_budget::Lease,
}

impl Input {
    fn validate(&self, caps: &Capabilities) -> Result<()> {
        let refs = self.references.len();
        if !caps.operations.contains(&self.kind)
            || refs > caps.max_refs()
            || (self.kind == Kind::Mask) != self.mask.is_some()
            || (self.kind == Kind::Reference && refs == 0)
            || (refs > 0
                && (!matches!(self.kind, Kind::Reference | Kind::Mask)
                    || !caps.operations.contains(&Kind::Reference)))
            || self.prompt.len() > 4096.min(caps.limits.max_prompt_bytes)
            || self.prompt.trim().is_empty()
            || self.prompt.chars().any(|c| {
                c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return Err(Fault::Invalid);
        }
        let mut decoded = self.mask.as_ref().map_or(0, |m| m.len());
        for image in std::iter::once(&self.image).chain(&self.references) {
            decoded = decoded
                .checked_add(image.pixels.len())
                .ok_or(Fault::Limit)?;
            if image.width.max(image.height) > MAX_SIDE.min(caps.limits.max_side)
                || decoded > (256 * MIB).min(caps.limits.max_decoded_bytes)
                || crate::viewport::checked_image_bytes(image.width, image.height)
                    != Some(image.pixels.len())
                || image.pixels.is_empty()
            {
                return Err(Fault::Limit);
            }
        }
        let count = match self.kind {
            Kind::Layers => 6.min(caps.limits.max_layers),
            Kind::ExtractAndFill => 2,
            _ => 1,
        };
        let estimate = self.image.pixels.len().saturating_mul(count);
        if estimate > (256 * MIB).min(caps.limits.max_decoded_bytes) {
            return Err(Fault::Limit);
        }
        // Avoid paying for a task whose maximum decoded result cannot fit.
        let _admission =
            pixels::reserve(estimate + MAX_JSON + MAX_OUTPUT + 8 * MIB).ok_or(Fault::Limit)?;
        if let Some(mask) = self.mask.as_ref() {
            if mask.len() != self.image.pixels.len()
                || !mask.chunks_exact(4).any(|p| p[3] == 0)
                || mask.chunks_exact(4).any(|p| !matches!(p[3], 0 | 255))
            {
                return Err(Fault::Invalid);
            }
        }
        Ok(())
    }

    pub(super) fn encode(&self, caps: &Capabilities, id: &str, cancel: &Cancel) -> Result<Wire> {
        self.validate(caps)?;
        let mut remaining = MAX_INPUT.min(caps.limits.max_input_bytes);
        let capacity = remaining.div_ceil(3) * 4 + 65536;
        let mut lease = pixels::reserve(capacity).ok_or(Fault::Limit)?;
        let mut bytes = Zeroizing::new(Vec::new());
        bytes
            .try_reserve_exact(capacity)
            .map_err(|_| Fault::Limit)?;
        if !lease.grow_to(bytes.capacity()) {
            return Err(Fault::Limit);
        }
        let meta = serde_json::json!({
            "version":1,"requestId":id,"configId":caps.config_id,"model":caps.model,
            "prompt":self.prompt.as_str(),"operation":self.kind,"redactionReviewed":self.reviewed
        });
        serde_json::to_writer(&mut *bytes, &meta).map_err(|_| Fault::Invalid)?;
        bytes.pop(); // Continue this object with streamed base64 strings.
        let mut asset = |out: &mut Vec<u8>, image: &Image, is_mask: bool| -> Result<()> {
            let limit = MAX_PNG.min(caps.limits.max_image_bytes).min(remaining);
            // The wire already owns the output allocation. Only the row and
            // compressor scratch remain live in addition to the source pixels.
            let _scratch = pixels::reserve(MIB).ok_or(Fault::Limit)?;
            out.push(b'"');
            {
                let mut sink = PngSink {
                    encoded: EncoderWriter::new(&mut *out, &STANDARD),
                    remaining: Some(limit),
                };
                png(image, &mut sink, is_mask, cancel)?;
                sink.encoded.finish().map_err(|_| Fault::Limit)?;
                remaining -= limit - sink.remaining.ok_or(Fault::Limit)?;
            }
            out.push(b'"');
            Ok(())
        };
        bytes.extend_from_slice(br#","image":"#);
        asset(&mut bytes, &self.image, false)?;
        bytes.extend_from_slice(br#","references":["#);
        for (i, image) in self.references.iter().enumerate() {
            if i != 0 {
                bytes.push(b',');
            }
            asset(&mut bytes, image, false)?;
        }
        bytes.push(b']');
        if let Some(mask) = self.mask.as_ref() {
            bytes.extend_from_slice(br#","mask":"#);
            asset(
                &mut bytes,
                &Image {
                    width: self.image.width,
                    height: self.image.height,
                    pixels: mask.clone(),
                },
                true,
            )?;
        }
        bytes.push(b'}');
        if bytes.len() > capacity {
            return Err(Fault::Limit);
        }
        Ok(Wire {
            bytes,
            _lease: lease,
        })
    }
}

pub(super) fn png(image: &Image, dst: impl Write, mask: bool, cancel: &Cancel) -> Result<()> {
    let mut encoder = png::Encoder::new(dst, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|_| Fault::Limit)?;
    let mut stream = writer.stream_writer().map_err(|_| Fault::Limit)?;
    let stride = image.width as usize * 4;
    let mut row = Zeroizing::new(vec![0; stride]);
    for source in image.pixels.chunks_exact(stride) {
        if cancel.is_stopped() {
            return Err(Fault::Stopped);
        }
        for (dst, src) in row.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
            let a = u32::from(src[3]);
            let straight = |c| ((u32::from(c) * 255 + a / 2) / a).min(255) as u8;
            if a == 0 || mask {
                dst.copy_from_slice(&[0, 0, 0, src[3]]);
            } else if a == 255 {
                dst.copy_from_slice(&[src[2], src[1], src[0], 255]);
            } else {
                dst.copy_from_slice(&[
                    straight(src[2]),
                    straight(src[1]),
                    straight(src[0]),
                    src[3],
                ]);
            }
        }
        stream.write_all(&row).map_err(|_| Fault::Limit)?;
    }
    stream.finish().map_err(|_| Fault::Limit)?;
    writer.finish().map_err(|_| Fault::Limit)
}
