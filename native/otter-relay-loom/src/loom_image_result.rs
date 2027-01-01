//! Validate the complete result set before returning any pixels to the editor.
//! The flow engine, not the transport, assigns roles to ordered planes.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::io::Cursor;

struct Status<'a> {
    version: u8,
    request_id: &'a str,
    state: &'a str,
    error: Option<&'a str>,
    upstream_cancellation: Option<&'a str>,
    result: Option<Output<'a>>,
}
otter_core::impl_json_object! {
    for Status<'a> (deny_unknown) {
        req "version" => version: u8,
        req "requestId" => request_id: &'a str,
        req "state" => state: &'a str,
        def "error" => error: Option<&'a str>,
        def "upstreamCancellation" => upstream_cancellation: Option<&'a str>,
        def "result" => result: Option<Output<'a>>,
    }
}
pub(super) struct Output<'a> {
    model: &'a str,
    images: Vec<Asset<'a>>,
}
otter_core::impl_json_object! {
    for Output<'a> (deny_unknown) {
        req "model" => model: &'a str,
        req "images" => images: Vec<Asset<'a>> [with images],
    }
}
struct Asset<'a> {
    png: &'a str,
    width: u32,
    height: u32,
    has_alpha: bool,
    opaque: bool,
    order: usize,
    sha256: &'a str,
}
otter_core::impl_json_object! {
    for Asset<'a> (deny_unknown) {
        req "png" => png: &'a str,
        req "width" => width: u32,
        req "height" => height: u32,
        req "hasAlpha" => has_alpha: bool,
        req "opaque" => opaque: bool,
        req "order" => order: usize,
        req "sha256" => sha256: &'a str,
    }
}

fn images<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<Asset<'de>>, D::Error> {
    struct Group;
    impl<'de> serde::de::Visitor<'de> for Group {
        type Value = Vec<Asset<'de>>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("at most six image assets")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut list = Vec::with_capacity(6);
            while let Some(asset) = seq.next_element()? {
                if list.len() == 6 {
                    return Err(serde::de::Error::custom("too many assets"));
                }
                list.push(asset);
            }
            Ok(list)
        }
    }
    d.deserialize_seq(Group)
}

pub(super) fn parse<'a>(data: &'a [u8], id: &str) -> Result<Option<Output<'a>>> {
    let reply: Status = crate::json_utf8::from_slice(data).map_err(|_| Fault::Invalid)?;
    if reply.version != 1
        || reply.request_id != id
        || reply
            .upstream_cancellation
            .is_some_and(|v| reply.state != "cancelled" || v != "notConfirmed")
    {
        return Err(Fault::Invalid);
    }
    match (reply.state, reply.result, reply.error) {
        ("queued" | "running", None, None) => Ok(None),
        ("succeeded", Some(output), None) => Ok(Some(output)),
        ("cancelled", None, _) => Err(Fault::Stopped),
        ("expired", None, _) => Err(Fault::Timeout),
        ("failed", None, Some("image_timeout")) => Err(Fault::Timeout),
        ("failed", None, _) => Err(Fault::Failed),
        _ => Err(Fault::Invalid),
    }
}

pub(super) fn decode(
    input: &RawInput,
    caps: &Capabilities,
    result: Output<'_>,
    cancel: &Cancel,
) -> Result<RawOutput> {
    if result.model != caps.model
        || result.images.is_empty()
        || result.images.len() > caps.limits.max_layers
    {
        return Err(Fault::Invalid);
    }
    // Admit the whole set before decompressing even the first plane. Independent
    // output pins may have different dimensions; charge each actual raster.
    let mut decoded = (256 * MIB).min(caps.limits.max_decoded_bytes);
    for (order, a) in result.images.iter().enumerate() {
        if a.order != order
            || a.width.min(a.height) == 0
            || a.width.max(a.height) > MAX_SIDE.min(caps.limits.max_side)
            || a.sha256.len() != 64
            || result.images[..order].iter().any(|v| v.sha256 == a.sha256)
        {
            return Err(Fault::Invalid);
        }
        let n = crate::viewport::checked_image_bytes(a.width, a.height).ok_or(Fault::Limit)?;
        decoded = decoded.checked_sub(n).ok_or(Fault::Limit)?;
    }
    let mut remaining = MAX_OUTPUT.min(caps.limits.max_output_bytes);
    let mut images: Vec<DecodedPlane> = Vec::with_capacity(result.images.len());
    for a in &result.images {
        let pixels = decode_asset(a, &mut remaining, cancel)?;
        let same = |other: &Image| {
            (other.width, other.height) == (a.width, a.height) && other.pixels == pixels
        };
        if same(&input.image)
            || input.references.iter().any(same)
            || images.iter().any(|p| same(&p.image))
        {
            return Err(Fault::Invalid);
        }
        images.push(DecodedPlane {
            image: Image {
                width: a.width,
                height: a.height,
                pixels,
            },
            has_alpha: a.has_alpha,
            opaque: a.opaque,
        });
    }
    Ok(RawOutput { images })
}

fn decode_asset(asset: &Asset<'_>, remaining: &mut usize, cancel: &Cancel) -> Result<Pixels> {
    if cancel.is_stopped() {
        return Err(Fault::Stopped);
    }
    let len = asset.png.len().div_ceil(4) * 3;
    if len == 0 || len > *remaining + 2 {
        return Err(Fault::Limit);
    }
    const WORKSPACE: usize = 8 * MIB;
    let _budget = pixels::reserve(len + WORKSPACE).ok_or(Fault::Limit)?;
    let mut buf = Zeroizing::new(vec![0; len]);
    let n = STANDARD
        .decode_slice(asset.png, &mut buf)
        .map_err(|_| Fault::Invalid)?;
    *remaining = remaining.checked_sub(n).ok_or(Fault::Limit)?;
    if format!("{:x}", Sha256::digest(&buf[..n])) != asset.sha256 {
        return Err(Fault::Invalid);
    }
    let mut cursor = Cursor::new(&buf[..n]);
    let mut decoder = png::Decoder::new_with_limits(&mut cursor, png::Limits { bytes: WORKSPACE });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|_| Fault::Invalid)?;
    let info = reader.info();
    if info.width != asset.width
        || info.height != asset.height
        || info.interlaced
        || info.animation_control.is_some()
    {
        return Err(Fault::Invalid);
    }
    let channels = match reader.output_color_type() {
        (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
        (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Eight) => 2,
        (png::ColorType::Grayscale, png::BitDepth::Eight) => 1,
        _ => return Err(Fault::Invalid),
    };
    let bytes =
        crate::viewport::checked_image_bytes(info.width, info.height).ok_or(Fault::Limit)?;
    let lease = pixels::reserve(bytes).ok_or(Fault::Limit)?;
    let mut out = vec![0; bytes];
    let mut min = 255;
    let mut max = 0;
    for row in out.chunks_exact_mut(asset.width as usize * 4) {
        if cancel.is_stopped() {
            return Err(Fault::Stopped);
        }
        let source = reader
            .next_row()
            .map_err(|_| Fault::Invalid)?
            .ok_or(Fault::Invalid)?
            .data();
        if source.len() != asset.width as usize * channels {
            return Err(Fault::Invalid);
        }
        match channels {
            4 => {
                for (src, dst) in source.chunks_exact(4).zip(row.chunks_exact_mut(4)) {
                    let a = src[3];
                    min = min.min(a);
                    max = max.max(a);
                    let premul = |c| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
                    dst.copy_from_slice(&[premul(src[2]), premul(src[1]), premul(src[0]), a]);
                }
            }
            3 => {
                max = 255;
                for (src, dst) in source.chunks_exact(3).zip(row.chunks_exact_mut(4)) {
                    dst.copy_from_slice(&[src[2], src[1], src[0], 255]);
                }
            }
            2 => {
                for (src, dst) in source.chunks_exact(2).zip(row.chunks_exact_mut(4)) {
                    let a = src[1];
                    min = min.min(a);
                    max = max.max(a);
                    let g = ((u32::from(src[0]) * u32::from(a) + 127) / 255) as u8;
                    dst.copy_from_slice(&[g, g, g, a]);
                }
            }
            _ => {
                max = 255;
                for (&g, dst) in source.iter().zip(row.chunks_exact_mut(4)) {
                    dst.copy_from_slice(&[g, g, g, 255]);
                }
            }
        }
    }
    reader.finish().map_err(|_| Fault::Invalid)?;
    drop(reader);
    if cursor.position() != n as u64
        || max == 0
        || asset.has_alpha != (min == 0)
        || asset.opaque != (min == 255)
    {
        return Err(Fault::Invalid);
    }
    Ok(Pixels::from_reserved(out, lease))
}
