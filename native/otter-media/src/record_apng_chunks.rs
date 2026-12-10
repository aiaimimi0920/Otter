//! PNG/APNG chunk serialization, IEEE CRC-32 calculation, `png::Encoder`
//! sub-rectangle RGB24 compression, and in-place `fcTL` / `acTL` patching.
use crate::anim_quantize::Rect;
use std::{
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

const fn make_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = make_crc_table();

pub(super) fn crc32_parts(parts: &[&[u8]]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &part in parts {
        for &b in part {
            let idx = ((crc ^ u32::from(b)) & 0xFF) as usize;
            crc = CRC_TABLE[idx] ^ (crc >> 8);
        }
    }
    !crc
}

pub(super) fn ihdr_payload(w: u16, h: u16) -> [u8; 13] {
    let mut buf = [0u8; 13];
    buf[0..4].copy_from_slice(&u32::from(w).to_be_bytes());
    buf[4..8].copy_from_slice(&u32::from(h).to_be_bytes());
    buf[8] = 8; // 8-bit depth
    buf[9] = 2; // 24-bit RGB
    buf
}

pub(super) fn actl_payload(num_frames: u32, num_plays: u32) -> [u8; 8] {
    let mut buf = [0u8; 8];
    buf[0..4].copy_from_slice(&num_frames.to_be_bytes());
    buf[4..8].copy_from_slice(&num_plays.to_be_bytes());
    buf
}

pub(super) fn patch_actl(num_frames: u32, num_plays: u32) -> [u8; 12] {
    let payload = actl_payload(num_frames, num_plays);
    let crc = crc32_parts(&[b"acTL", &payload]);
    let mut out = [0u8; 12];
    out[0..8].copy_from_slice(&payload);
    out[8..12].copy_from_slice(&crc.to_be_bytes());
    out
}

pub(super) fn fctl_payload(seq: u32, rect: Rect, delay_ms: u16) -> [u8; 26] {
    let mut buf = [0u8; 26];
    buf[0..4].copy_from_slice(&seq.to_be_bytes());
    buf[4..8].copy_from_slice(&u32::from(rect.width).to_be_bytes());
    buf[8..12].copy_from_slice(&u32::from(rect.height).to_be_bytes());
    buf[12..16].copy_from_slice(&u32::from(rect.x).to_be_bytes());
    buf[16..20].copy_from_slice(&u32::from(rect.y).to_be_bytes());
    buf[20..22].copy_from_slice(&delay_ms.to_be_bytes());
    buf[22..24].copy_from_slice(&1000u16.to_be_bytes());
    // dispose_op = 0 (NONE), blend_op = 0 (SOURCE)
    buf
}

pub(super) fn patch_fctl_delay(payload: &mut [u8; 26], delay_ms: u16) -> [u8; 30] {
    payload[20..22].copy_from_slice(&delay_ms.to_be_bytes());
    let crc = crc32_parts(&[b"fcTL", payload]);
    let mut out = [0u8; 30];
    out[0..26].copy_from_slice(payload);
    out[26..30].copy_from_slice(&crc.to_be_bytes());
    out
}

pub(super) fn write_bytes<W: Write>(
    out: &mut W,
    end: &mut u64,
    quota: u64,
    stop: &AtomicBool,
    bytes: &[u8],
) -> io::Result<()> {
    if stop.load(Ordering::Acquire) {
        return Err(io::Error::other("recording cancelled"));
    }
    let next = end
        .checked_add(bytes.len() as u64)
        .filter(|&n| n <= quota)
        .ok_or_else(|| io::Error::other("APNG output quota exceeded"))?;
    *end = next;
    out.write_all(bytes)
}

pub(super) fn write_chunk<W: Write>(
    out: &mut W,
    end: &mut u64,
    quota: u64,
    stop: &AtomicBool,
    kind: &[u8; 4],
    parts: &[&[u8]],
) -> io::Result<u64> {
    if stop.load(Ordering::Acquire) {
        return Err(io::Error::other("recording cancelled"));
    }
    let payload_len: usize = parts.iter().map(|p| p.len()).sum();
    let len_u32 =
        u32::try_from(payload_len).map_err(|_| io::Error::other("APNG chunk length overflow"))?;
    let next = end
        .checked_add(12 + u64::from(len_u32))
        .filter(|&n| n <= quota)
        .ok_or_else(|| io::Error::other("APNG output quota exceeded"))?;
    *end = next;
    out.write_all(&len_u32.to_be_bytes())?;
    out.write_all(kind)?;
    let data_pos = next - 4 - u64::from(len_u32);
    for &part in parts {
        out.write_all(part)?;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in kind {
        crc = CRC_TABLE[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    for &part in parts {
        for &b in part {
            crc = CRC_TABLE[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
        }
    }
    out.write_all(&(!crc).to_be_bytes())?;
    Ok(data_pos)
}

pub(super) fn bgra_rect_to_rgb24(
    current: &[u8],
    canvas_w: u16,
    rect: Rect,
    dst: &mut [u8],
    stop: &AtomicBool,
) -> io::Result<()> {
    let stride = usize::from(canvas_w) * 4;
    let rw = usize::from(rect.width);
    let row_bytes = rw * 4;
    let rgb_row = rw * 3;
    for (row_idx, dst_row) in dst.chunks_exact_mut(rgb_row).enumerate() {
        if stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording cancelled"));
        }
        let start = (usize::from(rect.y) + row_idx) * stride + usize::from(rect.x) * 4;
        for (src, out_px) in current[start..start + row_bytes]
            .chunks_exact(4)
            .zip(dst_row.chunks_exact_mut(3))
        {
            out_px[0] = src[2];
            out_px[1] = src[1];
            out_px[2] = src[0];
        }
    }
    Ok(())
}

pub(super) fn compress_rgb_idat(
    rgb: &[u8],
    w: u16,
    h: u16,
    png_scratch: &mut Vec<u8>,
    idat_out: &mut Vec<u8>,
) -> io::Result<()> {
    png_scratch.clear();
    let mut info = png::Info::with_size(u32::from(w), u32::from(h));
    info.color_type = png::ColorType::Rgb;
    info.bit_depth = png::BitDepth::Eight;
    let mut encoder = png::Encoder::with_info(&mut *png_scratch, info).map_err(io::Error::other)?;
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::Filter::Adaptive);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    writer.write_image_data(rgb).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;

    idat_out.clear();
    let mut pos = PNG_SIGNATURE.len();
    while pos + 12 <= png_scratch.len() {
        let len = u32::from_be_bytes(png_scratch[pos..pos + 4].try_into().unwrap()) as usize;
        let kind = &png_scratch[pos + 4..pos + 8];
        let end = pos + 8 + len;
        if end + 4 > png_scratch.len() {
            return Err(io::Error::other("truncated internal PNG stream"));
        }
        if kind == b"IDAT" {
            idat_out.extend_from_slice(&png_scratch[pos + 8..end]);
        }
        pos = end + 4;
    }
    if idat_out.is_empty() {
        return Err(io::Error::other("empty PNG IDAT payload"));
    }
    Ok(())
}
