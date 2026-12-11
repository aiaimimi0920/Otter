//! Validate APNG controls once and index compressed frame chunks, not expanded pixels.
use crate::{
    anim_composite::Area,
    anim_encoded::Encoded,
    anim_frame_stream::Stream,
    anim_sequence::{check_cancel, frame_bytes, invalid, MAX_FRAMES},
    record_apng_chunks::crc32_parts,
};
use std::{io, ops::Range};

pub(crate) const MAX_CHUNKS: usize = MAX_FRAMES * 8;

pub(crate) struct Frame {
    pub area: Area,
    pub delay_ms: u32,
    pub dispose: u8,
    pub over: bool,
    data: Vec<(Range<u64>, u32)>,
    uses_idat: bool,
}

pub(crate) struct Index {
    pub size: [u32; 2],
    pub frames: Vec<Frame>,
    ihdr: [u8; 13],
    shared: Vec<Range<u64>>,
}

fn be(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().unwrap())
}

impl Index {
    pub fn new(input: &Encoded, stop: &dyn Fn() -> bool) -> io::Result<Self> {
        let bad = || invalid("Malformed APNG chunk/control sequence");
        if input.read::<8>(0)? != crate::anim_container_sniff::PNG {
            return Err(bad());
        }
        let mut out = Self {
            size: [0; 2],
            frames: Vec::new(),
            ihdr: [0; 13],
            shared: Vec::new(),
        };
        let (mut at, mut sequence, mut count, mut idat, mut ended) = (8, 0, None, false, false);
        let mut chunks = 0;
        while at < input.len() {
            check_cancel(stop)?;
            chunks += 1;
            // Some encoders split one frame across several IDAT/fdAT records.
            if chunks > MAX_CHUNKS || ended || input.len() - at < 12 {
                return Err(bad());
            }
            let header = input.read::<8>(at)?;
            let len = be(&header);
            if len > 0x7fff_ffff || u64::from(len) > input.len() - at - 12 {
                return Err(bad());
            }
            let start = at + 8;
            let end = start + u64::from(len);
            let crc = be(&input.read::<4>(end)?);
            let kind = &header[4..8];
            // A disk scan admits only the structure and tiny controls. The PNG
            // decoder verifies CRCs of the actual image data when it reads them.
            if let Encoded::Memory(bytes) = input {
                verify(kind, &bytes[start as usize..end as usize], crc)?;
            }
            if at == 8 && (kind != b"IHDR" || len != 13) {
                return Err(bad());
            }
            match kind {
                b"IHDR" if at == 8 && len == 13 => {
                    out.ihdr = checked(input, start, kind, crc)?;
                    out.size = [be(&out.ihdr), be(&out.ihdr[4..])];
                    frame_bytes(out.size)?;
                }
                b"acTL" if !idat && count.is_none() && len == 8 => {
                    let body: [u8; 8] = checked(input, start, kind, crc)?;
                    let n = be(&body) as usize;
                    if !(2..=MAX_FRAMES).contains(&n) {
                        return Err(bad());
                    }
                    count = Some(n);
                }
                b"fcTL" if count.is_some() && len == 26 => {
                    let body: [u8; 26] = checked(input, start, kind, crc)?;
                    if be(&body) != sequence || out.frames.last().is_some_and(|f| f.data.is_empty())
                    {
                        return Err(bad());
                    }
                    sequence += 1;
                    let size = [be(&body[4..]), be(&body[8..])];
                    let origin = [be(&body[12..]), be(&body[16..])];
                    if (!idat && (size != out.size || origin != [0; 2]))
                        || body[24] > 2
                        || body[25] > 1
                        || out.frames.len() >= count.unwrap()
                    {
                        return Err(bad());
                    }
                    let num = u16::from_be_bytes(body[20..22].try_into().unwrap()) as u32;
                    let den = u16::from_be_bytes(body[22..24].try_into().unwrap()) as u32;
                    out.frames.push(Frame {
                        area: Area::new(out.size, origin, size)?,
                        delay_ms: num * 1000 / if den == 0 { 100 } else { den },
                        dispose: body[24],
                        over: body[25] == 1,
                        data: Vec::new(),
                        uses_idat: false,
                    });
                }
                b"IDAT" if count.is_some() && out.frames.len() <= 1 => {
                    // Without an earlier fcTL, IDAT is the non-animation fallback.
                    if let Some(frame) = out.frames.first_mut() {
                        if !frame.data.is_empty() && !frame.uses_idat {
                            return Err(bad());
                        }
                        frame.uses_idat = true;
                        frame.data.push((start..end, crc));
                    }
                    idat = true;
                }
                b"fdAT" if idat && len >= 4 && !out.frames.is_empty() => {
                    let number = input.read::<4>(start)?;
                    if be(&number) != sequence {
                        return Err(bad());
                    }
                    sequence += 1;
                    let frame = out.frames.last_mut().unwrap();
                    if frame.uses_idat {
                        return Err(bad());
                    }
                    let crc = crate::anim_png_crc::for_idat(&number, len - 4, crc);
                    frame.data.push((start + 4..end, crc));
                }
                b"PLTE" | b"tRNS" if !idat && len <= 768 => {
                    if out.shared.len() >= 2 {
                        return Err(bad());
                    }
                    out.shared.push(at..end + 4);
                }
                b"IEND" if len == 0 => {
                    verify(kind, &[], crc)?;
                    ended = true;
                }
                b"IHDR" | b"acTL" | b"fcTL" | b"fdAT" | b"IDAT" | b"PLTE" | b"tRNS" => {
                    return Err(bad())
                }
                _ if kind[0] & 32 == 0 => return Err(bad()),
                _ => {}
            }
            at = end + 4;
        }
        if !ended || count != Some(out.frames.len()) || out.frames.iter().any(|f| f.data.is_empty())
        {
            return Err(bad());
        }
        Ok(out)
    }

    pub fn stream<'a>(
        &'a self,
        input: &'a Encoded,
        index: usize,
        stop: &'a dyn Fn() -> bool,
    ) -> Stream<'a> {
        let frame = &self.frames[index];
        Stream::png(
            input,
            self.ihdr,
            frame.area.size,
            self.shared.iter().cloned(),
            frame.data.iter().cloned(),
            stop,
        )
    }
}

fn checked<const N: usize>(input: &Encoded, at: u64, kind: &[u8], crc: u32) -> io::Result<[u8; N]> {
    let bytes = input.read::<N>(at)?;
    if input.is_disk() {
        verify(kind, &bytes, crc)?;
    }
    Ok(bytes)
}

fn verify(kind: &[u8], body: &[u8], crc: u32) -> io::Result<()> {
    if crc32_parts(&[kind, body]) != crc {
        return Err(invalid("APNG chunk CRC mismatch"));
    }
    Ok(())
}
