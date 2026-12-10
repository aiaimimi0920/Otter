//! GIF screen table and graphic-control metadata, indexed once per sequence.
use crate::{
    anim_composite::Area,
    anim_container_sniff::{gif_size, GifFrame},
    anim_encoded::Encoded,
    anim_sequence::{check_cancel, frame_bytes, invalid, MAX_FRAMES},
};
use std::{
    io::{self, BufReader, Cursor, Read, Seek},
    ops::Range,
};

pub(crate) struct Frame {
    pub control: GifFrame,
    pub area: Area,
    flags: u8,
    data: Range<u64>,
}

pub(crate) struct Index {
    pub size: [u32; 2],
    pub frames: Vec<Frame>,
    pub background: [u8; 4],
    pub frame_capacity: usize,
    header: Vec<u8>,
}

impl Index {
    pub fn new(input: &Encoded, stop: &dyn Fn() -> bool) -> io::Result<Self> {
        match input {
            Encoded::Memory(bytes) => scan(&mut Cursor::new(&**bytes), stop),
            Encoded::Disk(disk) => scan(&mut BufReader::new(disk.reader()?), stop),
        }
    }

    pub fn read_frame(
        &self,
        input: &Encoded,
        index: usize,
        out: &mut Vec<u8>,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        let frame = &self.frames[index];
        let [w, h] = frame.area.size.map(|extent| extent as u16);
        out.clear();
        out.extend(&self.header);
        out[6..8].copy_from_slice(&w.to_le_bytes());
        out[8..10].copy_from_slice(&h.to_le_bytes());
        if let Some(transparent) = frame.control.transparent {
            out[..6].copy_from_slice(b"GIF89a");
            out.extend([0x21, 0xf9, 4, 1, 0, 0, transparent, 0]);
        }
        out.extend([0x2c, 0, 0, 0, 0]); // local rectangle at the origin
        out.extend(w.to_le_bytes());
        out.extend(h.to_le_bytes());
        out.push(frame.flags);
        let header = out.len();
        let end = header + (frame.data.end - frame.data.start) as usize;
        out.resize(end, 0);
        let mut at = frame.data.start;
        for chunk in out[header..end].chunks_mut(16 * 1024) {
            check_cancel(stop)?;
            input.read_exact_at(at, chunk)?;
            at += chunk.len() as u64;
        }
        out.push(0x3b);
        Ok(())
    }
}

fn scan(reader: &mut (impl Read + Seek), stop: &dyn Fn() -> bool) -> io::Result<Index> {
    let bad = || invalid("Malformed GIF blocks");
    let mut header = [0; 13];
    reader.read_exact(&mut header)?;
    if !matches!(&header[..6], b"GIF87a" | b"GIF89a") {
        return Err(bad());
    }
    let size = gif_size(&header).unwrap();
    frame_bytes(size)?;
    let table = palette_size(header[10]);
    let mut palette = [0; 768];
    reader.read_exact(&mut palette[..table])?;
    let mut frames = Vec::new();
    let mut control = GifFrame::default();
    let mut largest = 0;
    loop {
        check_cancel(stop)?;
        match byte(reader)? {
            0x3b => break,
            0x21 => {
                let label = byte(reader)?;
                if label == 0xf9 {
                    let mut gce = [0; 6];
                    reader.read_exact(&mut gce)?;
                    if gce[0] != 4 || gce[5] != 0 {
                        return Err(bad());
                    }
                    control.dispose = (gce[1] >> 2) & 7;
                    control.delay = le16(&gce[2..4]) * 10;
                    control.transparent = (gce[1] & 1 != 0).then_some(gce[4]);
                } else {
                    if label == 1 {
                        control = GifFrame::default();
                    }
                    skip_subblocks(reader, stop)?;
                }
            }
            0x2c => {
                let mut desc = [0; 9];
                reader.read_exact(&mut desc)?;
                control.origin = [le16(&desc[..2]), le16(&desc[2..4])];
                control.size = [le16(&desc[4..6]), le16(&desc[6..8])];
                let area = Area::new(size, control.origin, control.size)?;
                if frames.len() == MAX_FRAMES {
                    return Err(invalid("GIF frames exceed admission"));
                }
                let start = reader.stream_position()?;
                reader.seek_relative((1 + palette_size(desc[8])) as i64)?;
                skip_subblocks(reader, stop)?;
                let end = reader.stream_position()?;
                largest = largest.max(end - start);
                frames.push(Frame {
                    control: std::mem::take(&mut control),
                    area,
                    flags: desc[8],
                    data: start..end,
                });
            }
            _ => return Err(bad()),
        }
    }
    if frames.len() < 2 {
        return Err(invalid("GIF frames exceed admission"));
    }
    let off = usize::from(header[11]) * 3;
    let background = if off < table && frames[0].control.transparent.is_none() {
        [palette[off + 2], palette[off + 1], palette[off], 255]
    } else {
        [0; 4]
    };
    let mut header = header.to_vec();
    header.extend(&palette[..table]);
    let frame_capacity = usize::try_from(largest + header.len() as u64 + 19)
        .map_err(|_| invalid("GIF encoded frame exceeds admission"))?;
    Ok(Index {
        size,
        frames,
        background,
        frame_capacity,
        header,
    })
}

fn le16(bytes: &[u8]) -> u32 {
    u32::from(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn palette_size(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        6 << (flags & 7)
    }
}

fn byte(reader: &mut impl Read) -> io::Result<u8> {
    let mut value = [0];
    reader.read_exact(&mut value)?;
    Ok(value[0])
}

fn skip_subblocks(reader: &mut (impl Read + Seek), stop: &dyn Fn() -> bool) -> io::Result<()> {
    loop {
        check_cancel(stop)?;
        let len = byte(reader)?;
        if len == 0 {
            return Ok(());
        }
        reader.seek_relative(i64::from(len))?;
    }
}
