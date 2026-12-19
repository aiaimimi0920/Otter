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

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
impl Input {
    pub(super) fn check_kind(&self, caps: &Capabilities) -> Result<()> {
        let refs = self.references.len();
        if !caps.operations.contains(&self.kind)
            || refs > caps.max_refs()
            || (self.kind == Kind::Mask) != self.mask.is_some()
            || (self.kind == Kind::Reference && refs == 0)
            || (refs > 0
                && (!matches!(self.kind, Kind::Reference | Kind::Mask)
                    || !caps.operations.contains(&Kind::Reference)))
        {
            return Err(Fault::Invalid);
        }
        Ok(())
    }

    #[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
    pub(super) fn encode(&self, caps: &Capabilities, id: &str, cancel: &Cancel) -> Result<Wire> {
        self.check_kind(caps)?;
        RawInput {
            image: self.image.clone(),
            references: self.references.clone(),
            mask: self.mask.clone(),
            prompt: self.prompt.clone(),
            reviewed: self.reviewed,
            background: None,
            image_size: None,
            aspect_ratio: None,
        }
        .encode(caps, id, cancel)
    }
}

impl RawInput {
    fn validate(&self, caps: &Capabilities) -> Result<()> {
        if self.references.len() > caps.max_refs()
            || self
                .background
                .as_deref()
                .is_some_and(|b| !matches!(b, "transparent" | "opaque"))
            || self
                .image_size
                .as_deref()
                .is_some_and(|s| !matches!(s, "1K" | "2K" | "4K"))
            || self
                .aspect_ratio
                .as_deref()
                .is_some_and(|r| !crate::ai_flow_grid::valid_ratio(r))
            || self.prompt.len() > 4096.min(caps.limits.max_prompt_bytes)
            || self.prompt.trim().is_empty()
            || self.prompt.chars().any(|c| {
                (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                    || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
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
        caps.admit_output(&self.image, 1)?;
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
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Meta<'a> {
            version: u32,
            request_id: &'a str,
            config_id: &'a str,
            model: &'a str,
            prompt: &'a str,
            redaction_reviewed: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            background: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            image_size: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            aspect_ratio: Option<&'a str>,
        }
        otter_core::json_utf8::to_dyn_writer(
            &mut *bytes,
            &Meta {
                version: 1,
                request_id: id,
                config_id: &caps.config_id,
                model: &caps.model,
                prompt: self.prompt.as_str(),
                redaction_reviewed: self.reviewed,
                background: self.background.as_deref(),
                image_size: self.image_size.as_deref(),
                aspect_ratio: self.aspect_ratio.as_deref(),
            },
        )
        .map_err(|_| Fault::Invalid)?;
        bytes.pop(); // Continue this object with streamed base64 strings.
        let mut asset = |out: &mut Vec<u8>, image: &Image, is_mask: bool| -> Result<()> {
            asset_png(
                out,
                image,
                is_mask,
                cancel,
                &mut remaining,
                caps.limits.max_image_bytes,
            )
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

fn asset_png(
    out: &mut Vec<u8>,
    image: &Image,
    mask: bool,
    cancel: &Cancel,
    remaining: &mut usize,
    max: usize,
) -> Result<()> {
    let limit = MAX_PNG.min(max).min(*remaining);
    let _scratch = pixels::reserve(MIB).ok_or(Fault::Limit)?;
    out.push(b'"');
    {
        let mut sink = PngSink {
            encoded: EncoderWriter::new(&mut *out, &STANDARD),
            remaining: Some(limit),
        };
        png(image, &mut sink, mask, cancel)?;
        sink.encoded.finish().map_err(|_| Fault::Limit)?;
        *remaining -= limit - sink.remaining.ok_or(Fault::Limit)?;
    }
    out.push(b'"');
    Ok(())
}

impl PolishRequest {
    pub(super) fn encode(&self, caps: &Capabilities, id: &str, cancel: &Cancel) -> Result<Wire> {
        if self.images.len() > 6
            || [&self.system_prompt, &self.user_prompt]
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 8192 || s.contains('\0'))
        {
            return Err(Fault::Invalid);
        }
        let mut remaining = 12 * MIB;
        let capacity = remaining / 3 * 4 + 65536;
        let mut lease = pixels::reserve(capacity).ok_or(Fault::Limit)?;
        let mut bytes = Zeroizing::new(Vec::new());
        bytes
            .try_reserve_exact(capacity)
            .map_err(|_| Fault::Limit)?;
        if !lease.grow_to(bytes.capacity()) {
            return Err(Fault::Limit);
        }
        let meta = otter_core::json_obj_lit! {
            "version" => 1,
            "configId" => caps.config_id.as_str(),
            "requestId" => id,
            "redactionReviewed" => self.reviewed,
            "systemPrompt" => self.system_prompt.as_str(),
            "userPrompt" => self.user_prompt.as_str(),
        };
        serde_json::to_writer(&mut *bytes, &meta).map_err(|_| Fault::Invalid)?;
        if bytes.len() > 65000 {
            return Err(Fault::Limit);
        }
        bytes.pop();
        bytes.extend_from_slice(br#","images":["#);
        for (i, img) in self.images.iter().enumerate() {
            if cancel.is_stopped() {
                return Err(Fault::Stopped);
            }
            if i != 0 {
                bytes.push(b',');
            }
            let small = crate::ai_flow_grid::thumbnail(img, 512)?;
            asset_png(&mut bytes, &small, false, cancel, &mut remaining, MAX_PNG)?;
        }
        bytes.extend_from_slice(b"]}");
        Ok(Wire {
            bytes,
            _lease: lease,
        })
    }
}

pub(super) fn png(image: &Image, mut dst: impl Write, mask: bool, cancel: &Cancel) -> Result<()> {
    png_dyn(image, &mut dst, mask, cancel)
}

fn png_dyn(image: &Image, dst: &mut dyn Write, mask: bool, cancel: &Cancel) -> Result<()> {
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
        if mask {
            for (dst_px, src_px) in row.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
                dst_px.copy_from_slice(&[0, 0, 0, src_px[3]]);
            }
        } else {
            otter_core::pixel_alpha::unpremultiply_pbgra_to_rgba_row(source, &mut row);
        }
        stream.write_all(&row).map_err(|_| Fault::Limit)?;
    }
    stream.finish().map_err(|_| Fault::Limit)?;
    writer.finish().map_err(|_| Fault::Limit)
}
