//! Check rectangle and codec dimensions before image-webp can allocate a subframe.
use crate::{
    anim_composite::Area,
    anim_encoded::Encoded,
    anim_sequence::{check_cancel, invalid},
};
use std::{io, ops::Range};

struct Chunk {
    kind: [u8; 4],
    body: Range<u64>,
    next: u64,
}

fn chunk(input: &Encoded, at: u64, limit: u64) -> io::Result<Chunk> {
    let bad = || invalid("Malformed WebP animation chunk");
    if limit.saturating_sub(at) < 8 {
        return Err(bad());
    }
    let header = input.read::<8>(at)?;
    let len = u64::from(u32::from_le_bytes(header[4..].try_into().unwrap()));
    let end = at + 8 + len;
    let next = end + (len & 1);
    if next > limit {
        return Err(bad());
    }
    Ok(Chunk {
        kind: header[..4].try_into().unwrap(),
        body: at + 8..end,
        next,
    })
}

fn len(range: &Range<u64>) -> u64 {
    range.end - range.start
}

fn le24(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
}

pub(crate) struct Cost {
    pub frames: Vec<Frame>,
    pub work: usize,
    pub size: [u32; 2],
    pub background: [u8; 4],
}

pub(crate) struct Frame {
    pub area: Area,
    pub data: Range<u64>,
    pub delay_ms: u32,
    pub replace: bool,
    pub dispose: bool,
}

pub(crate) fn validate(input: &Encoded, stop: &dyn Fn() -> bool) -> io::Result<Cost> {
    let malformed = || invalid("Malformed WebP animation chunk");
    let header = input.read::<12>(0)?;
    let riff = u64::from(u32::from_le_bytes(header[4..8].try_into().unwrap()));
    if &header[..4] != b"RIFF" || &header[8..] != b"WEBP" || riff + 8 != input.len() {
        return Err(malformed());
    }
    let extended = chunk(input, 12, input.len())?;
    if &extended.kind != b"VP8X" || len(&extended.body) != 10 {
        return Err(malformed());
    }
    let body = input.read::<10>(extended.body.start)?;
    if body[0] & 2 == 0 {
        return Err(malformed());
    }
    let size = [le24(&body[4..]) + 1, le24(&body[7..]) + 1];
    crate::anim_sequence::frame_bytes(size)?;
    let mut at = extended.next;
    let mut cost = Cost {
        frames: Vec::new(),
        work: 0,
        size,
        background: [0; 4],
    };
    let mut animation = false;
    let mut chunks = 0;
    while at < input.len() {
        check_cancel(stop)?;
        chunks += 1;
        if chunks > 16384 {
            return Err(malformed());
        }
        let Chunk { kind, body, next } = chunk(input, at, input.len())?;
        at = next;
        if &kind == b"ANIM" {
            if animation || len(&body) != 6 || !cost.frames.is_empty() {
                return Err(malformed());
            }
            animation = true;
            let body = input.read::<4>(body.start)?;
            cost.background = crate::anim_composite::pbgra(&[body[2], body[1], body[0], body[3]]);
        }
        if &kind != b"ANMF" {
            continue;
        }
        if len(&body) < 16 {
            return Err(malformed());
        }
        let header = input.read::<16>(body.start)?;
        if !animation || header[15] & !3 != 0 {
            return Err(malformed());
        }
        let origin = [le24(&header) * 2, le24(&header[3..]) * 2];
        let extent = [le24(&header[6..]) + 1, le24(&header[9..]) + 1];
        let area = Area::new(size, origin, extent)?;
        let data = body.start + 16..body.end;
        let work = frame_work(input, data.clone(), extent)?
            .ok_or_else(|| invalid("WebP frame is malformed or exceeds bounded codec admission"))?;
        cost.frames.push(Frame {
            area,
            data,
            delay_ms: le24(&header[12..]),
            dispose: header[15] & 1 != 0,
            replace: header[15] & 2 != 0,
        });
        if cost.frames.len() > crate::anim_sequence::MAX_FRAMES {
            return Err(invalid("WebP animation frame count exceeds admission"));
        }
        cost.work = cost.work.max(work + (extent[0] * extent[1] * 4) as usize);
    }
    if cost.frames.len() < 2 {
        return Err(malformed());
    }
    Ok(cost)
}

fn prefix<const N: usize>(input: &Encoded, offset: u64, end: u64) -> io::Result<([u8; N], usize)> {
    if offset > end {
        return Err(invalid("Truncated WebP codec header"));
    }
    let mut bytes = [0; N];
    let n = (end - offset).min(N as u64) as usize;
    input.read_exact_at(offset, &mut bytes[..n])?;
    Ok((bytes, n))
}

fn frame_work(input: &Encoded, data: Range<u64>, [w, h]: [u32; 2]) -> io::Result<Option<usize>> {
    let first = chunk(input, data.start, data.end)?;
    let alpha = &first.kind == b"ALPH";
    if alpha {
        let (header, n) = prefix::<32>(input, first.body.start, first.body.end)?;
        match (n != 0).then_some(header[0] & 3) {
            Some(0) if len(&first.body) == 1 + u64::from(w * h) => {}
            Some(1) if crate::anim_webp_lossless_gate::bounded(&header[1..n]).is_some() => {}
            _ => return Ok(None),
        }
    }
    let color = if alpha {
        chunk(input, first.next, data.end)?
    } else {
        first
    };
    if color.next != data.end {
        return Ok(None);
    }
    let pixels = (w * h) as usize;
    let (header, n) = prefix::<32>(input, color.body.start, color.body.end)?;
    Ok(match (&color.kind, alpha) {
        (b"VP8L", false) => {
            let dimensions = u32::from_le_bytes(header[1..5].try_into().unwrap());
            if n < 6
                || header[0] != 0x2f
                || [(dimensions & 0x3fff) + 1, ((dimensions >> 14) & 0x3fff) + 1] != [w, h]
                || crate::anim_webp_lossless_gate::bounded(&header[5..n]).is_none()
            {
                return Ok(None);
            }
            // Frame, lossless transforms, entropy image and inverse-predictor rows.
            Some(pixels * 7 + w as usize * 16)
        }
        (b"VP8 ", _) => {
            let dimension =
                |at| u32::from(u16::from_le_bytes([header[at], header[at + 1]]) & 0x3fff);
            if n < 10
                || header[0] & 1 != 0
                || header[3..6] != [0x9d, 0x01, 0x2a]
                || [dimension(6), dimension(8)] != [w, h]
            {
                return Ok(None);
            }
            let padded = w.div_ceil(16) as usize * h.div_ceil(16) as usize * 16 * 16;
            // Y/U/V, conversion and optional alpha expansion. The VP8 bitreader
            // also duplicates partitions and grows a byte Vec for the final one.
            let partition_cost = usize::try_from(len(&color.body))
                .ok()
                .and_then(|bytes| bytes.checked_mul(4))
                .and_then(|bytes| bytes.checked_add(padded * 2 + pixels * 10));
            partition_cost.filter(|&work| work <= crate::anim_sequence::PIXEL_LIMIT)
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn append(out: &mut Vec<u8>, kind: &[u8; 4], bytes: &[u8]) {
        out.extend(kind);
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
        if bytes.len() % 2 != 0 {
            out.push(0);
        }
    }

    #[test]
    fn anim_webp_admission_rejects_unbounded_color_and_compressed_alpha_before_decode() {
        for meta in [false, true] {
            let mut color = Vec::new();
            append(
                &mut color,
                b"VP8L",
                &[0x2f, 0, 0, 0, 0, u8::from(meta) << 2],
            );
            let end = color.len() as u64;
            assert_eq!(
                frame_work(&Encoded::Memory(color.into()), 0..end, [1, 1])
                    .unwrap()
                    .is_some(),
                !meta
            );
            let mut alpha = Vec::new();
            append(&mut alpha, b"ALPH", &[1, u8::from(meta) << 2]);
            append(&mut alpha, b"VP8 ", &[0, 0, 0, 0x9d, 1, 0x2a, 1, 0, 1, 0]);
            let end = alpha.len() as u64;
            assert_eq!(
                frame_work(&Encoded::Memory(alpha.into()), 0..end, [1, 1])
                    .unwrap()
                    .is_some(),
                !meta
            );
        }
    }
}
