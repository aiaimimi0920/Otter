//! Validate the complete result set before returning any pixels to the editor.
//! Roles are explicit, not inferred from the number of candidates.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::io::Cursor;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Status<'a> {
    version: u8,
    request_id: &'a str,
    state: &'a str,
    error: Option<&'a str>,
    upstream_cancellation: Option<&'a str>,
    #[serde(borrow)]
    result: Option<Output<'a>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Output<'a> {
    model: &'a str,
    kind: &'a str,
    #[serde(borrow, deserialize_with = "images")]
    images: Vec<Asset<'a>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset<'a> {
    png: &'a str,
    width: u32,
    height: u32,
    role: &'a str,
    order: usize,
    x: i32,
    y: i32,
    sha256: &'a str,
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
    let reply: Status = serde_json::from_slice(data).map_err(|_| Fault::Invalid)?;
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

fn role(kind: Kind, count: usize, order: usize) -> Result<&'static str> {
    match (kind, count, order) {
        (Kind::Edit | Kind::Mask | Kind::Reference, 1, 0) => Ok("edited"),
        (Kind::Extract, 1, 0) | (Kind::ExtractAndFill, 2, 1) => Ok("object"),
        (Kind::ExtractAndFill, 2, 0) | (Kind::Layers, 3..=6, 0) => Ok("background"),
        (Kind::Layers, 3..=6, _) => Ok("foreground"),
        _ => Err(Fault::Invalid),
    }
}

pub(super) fn decode(
    input: &Input,
    caps: &Capabilities,
    result: Output<'_>,
    cancel: &Cancel,
) -> Result<Candidate> {
    // Free edits may intentionally change the composition. Only those two
    // modes accept a new grid; never stretch a mask, cutout or layer group.
    let size = match (input.kind, result.images.as_slice()) {
        (Kind::Edit | Kind::Reference, [single]) => (single.width, single.height),
        _ => (input.image.width, input.image.height),
    };
    let count = result.images.len();
    if result.model != caps.model
        || count == 0
        || count > caps.limits.max_layers
        || result.kind != (if count == 1 { "single" } else { "layers" })
        || size.0.max(size.1) > MAX_SIDE.min(caps.limits.max_side)
        || crate::viewport::checked_image_bytes(size.0, size.1)
            .ok_or(Fault::Invalid)?
            .saturating_mul(count)
            > (256 * MIB).min(caps.limits.max_decoded_bytes)
    {
        return Err(Fault::Invalid);
    }
    let mut remaining = MAX_OUTPUT.min(caps.limits.max_output_bytes);
    let mut images = Vec::with_capacity(count);
    for (order, asset) in result.images.iter().enumerate() {
        if asset.order != order
            || asset.x != 0
            || asset.y != 0
            || (asset.width, asset.height) != size
            || asset.role != role(input.kind, count, order)?
            || asset.sha256.len() != 64
            || result.images[..order]
                .iter()
                .any(|a| a.sha256 == asset.sha256)
        {
            return Err(Fault::Invalid);
        }
        let mut pixels = decode_asset(asset, &mut remaining, cancel)?;
        if let Some(mask) = &input.mask {
            let dst = pixels.as_mut_unique().ok_or(Fault::Invalid)?;
            // Transparent = editable. Never trust a provider to respect a mask.
            for ((p, orig), m) in dst
                .chunks_exact_mut(4)
                .zip(input.image.pixels.chunks_exact(4))
                .zip(mask.chunks_exact(4))
            {
                if m[3] != 0 {
                    p.copy_from_slice(orig);
                }
            }
        }
        if pixels == input.image.pixels || images.contains(&pixels) {
            return Err(Fault::Invalid);
        }
        images.push(pixels);
    }
    Ok(Candidate {
        size,
        kind: input.kind,
        images,
        new_pin: input.kind == Kind::Extract,
    })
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
        for (src, dst) in source.chunks_exact(channels).zip(row.chunks_exact_mut(4)) {
            let a = src.get(3).copied().unwrap_or(255);
            min = min.min(a);
            max = max.max(a);
            let premul = |c| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
            dst.copy_from_slice(&[premul(src[2]), premul(src[1]), premul(src[0]), a]);
        }
    }
    reader.finish().map_err(|_| Fault::Invalid)?;
    drop(reader);
    if cursor.position() != n as u64
        || max == 0
        || (matches!(asset.role, "object" | "foreground") && min != 0)
        || (asset.role == "background" && min != 255)
    {
        return Err(Fault::Invalid);
    }
    Ok(Pixels::from_reserved(out, lease))
}
