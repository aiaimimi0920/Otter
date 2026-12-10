//! Seek over encoded payloads without allocating an owned file buffer for static images.
use crate::anim_container_sniff::{candidate_header, AnimFormat, PNG};
use std::io::{self, BufReader, Read, Seek, SeekFrom};

pub(crate) fn format(
    source: &mut (impl Read + Seek),
    stop: &dyn Fn() -> bool,
) -> io::Result<Option<AnimFormat>> {
    let result = (|| -> io::Result<_> {
        source.seek(SeekFrom::Start(0))?;
        let mut header = [0; 13];
        source.read_exact(&mut header)?;
        if !candidate_header(&header) {
            return Ok(None);
        }
        if header.starts_with(PNG) {
            source.seek(SeekFrom::Start(8))?;
            Ok(png(source, stop)?.then_some(AnimFormat::Apng))
        } else if header.starts_with(b"RIFF") {
            source.seek(SeekFrom::Start(12))?;
            Ok(webp(source, stop)?.then_some(AnimFormat::Webp))
        } else {
            skip(source, palette(header[10]))?;
            Ok(gif(&mut BufReader::new(source), stop)?.then_some(AnimFormat::Gif))
        }
    })();
    match result {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        value => value,
    }
}

fn skip(source: &mut (impl Read + Seek), bytes: u64) -> io::Result<()> {
    source.seek_relative(bytes as i64)
}

fn png(source: &mut (impl Read + Seek), stop: &dyn Fn() -> bool) -> io::Result<bool> {
    let mut animated = false;
    while !stop() {
        let mut chunk = [0; 8];
        source.read_exact(&mut chunk)?;
        let len = u64::from(u32::from_be_bytes(chunk[..4].try_into().unwrap()));
        match &chunk[4..] {
            b"IDAT" => return Ok(animated),
            b"IEND" => return Ok(false),
            b"acTL" if len == 8 => {
                let mut count = [0; 4];
                source.read_exact(&mut count)?;
                animated = u32::from_be_bytes(count) >= 2;
                skip(source, 8)?; // plays and CRC
            }
            _ => skip(source, len + 4)?,
        }
    }
    Ok(false)
}

fn webp(source: &mut (impl Read + Seek), stop: &dyn Fn() -> bool) -> io::Result<bool> {
    let mut chunk = [0; 8];
    source.read_exact(&mut chunk)?;
    if &chunk[..4] != b"VP8X" || chunk[4..] != 10u32.to_le_bytes() || byte(source)? & 2 == 0 {
        return Ok(false);
    }
    skip(source, 9)?;
    let (mut control, mut frames) = (false, 0);
    while !stop() {
        source.read_exact(&mut chunk)?;
        let len = u64::from(u32::from_le_bytes(chunk[4..].try_into().unwrap()));
        match &chunk[..4] {
            b"ANIM" if len == 6 => control = true,
            b"ANMF" if len >= 32 && control => {
                frames += 1;
                if frames == 2 {
                    return Ok(true);
                }
            }
            _ => {}
        }
        skip(source, len + (len & 1))?;
    }
    Ok(false)
}

fn palette(flags: u8) -> u64 {
    if flags & 0x80 == 0 {
        0
    } else {
        6 << (flags & 7)
    }
}

fn byte(source: &mut impl Read) -> io::Result<u8> {
    let mut data = [0];
    source.read_exact(&mut data)?;
    Ok(data[0])
}

fn gif(source: &mut (impl Read + Seek), stop: &dyn Fn() -> bool) -> io::Result<bool> {
    let mut frames = 0;
    while !stop() {
        match byte(source)? {
            0x21 => skip(source, 1)?, // extension label
            0x2c => {
                let mut descriptor = [0; 9];
                source.read_exact(&mut descriptor)?;
                frames += 1;
                if frames == 2 {
                    return Ok(true);
                }
                skip(source, palette(descriptor[8]) + 1)?; // palette and LZW code size
            }
            _ => return Ok(false),
        }
        while !stop() {
            let len = byte(source)?;
            if len == 0 {
                break;
            }
            skip(source, u64::from(len))?;
        }
    }
    Ok(false)
}
