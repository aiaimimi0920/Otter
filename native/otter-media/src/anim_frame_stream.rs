//! Present indexed compressed ranges as standalone codec streams without copying whole frames.
use crate::{anim_encoded::Encoded, anim_sequence::invalid, record_apng_chunks::crc32_parts};
use std::{
    borrow::Cow,
    io::{self, BufRead, Read, Seek, SeekFrom},
    ops::Range,
};

enum Piece<'a> {
    Header(Cow<'a, [u8]>),
    Payload(Range<u64>),
}

pub(crate) struct Stream<'a> {
    pieces: Vec<Piece<'a>>,
    ends: Vec<u64>,
    position: u64,
    input: &'a Encoded,
    stop: &'a dyn Fn() -> bool,
    buffer: [u8; 16 * 1024],
    cached: Range<u64>,
}

impl<'a> Stream<'a> {
    fn new(input: &'a Encoded, pieces: Vec<Piece<'a>>, stop: &'a dyn Fn() -> bool) -> Self {
        let mut total = 0;
        let ends = pieces
            .iter()
            .map(|p| {
                total += match p {
                    Piece::Header(bytes) => bytes.len() as u64,
                    Piece::Payload(range) => range.end - range.start,
                };
                total
            })
            .collect();
        Self {
            pieces,
            ends,
            position: 0,
            input,
            stop,
            buffer: [0; 16 * 1024],
            cached: 0..0,
        }
    }

    pub fn webp(
        input: &'a Encoded,
        payload: Range<u64>,
        [w, h]: [u32; 2],
        stop: &'a dyn Fn() -> bool,
    ) -> io::Result<Self> {
        // Force RGBA output, including opaque VP8L; avoid the codec's extra RGB conversion raster.
        let mut header = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x10\0\0\0".to_vec();
        if input.read::<4>(payload.start)? == *b"VP8 " {
            header[20] = 0;
        }
        header.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
        header.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
        let length = u32::try_from(22 + payload.end - payload.start)
            .map_err(|_| invalid("WebP frame exceeds RIFF length"))?;
        header[4..8].copy_from_slice(&length.to_le_bytes());
        Ok(Self::new(
            input,
            vec![Piece::Header(Cow::Owned(header)), Piece::Payload(payload)],
            stop,
        ))
    }

    pub fn png(
        input: &'a Encoded,
        mut ihdr: [u8; 13],
        size: [u32; 2],
        shared: impl Iterator<Item = Range<u64>>,
        data: impl Iterator<Item = (Range<u64>, u32)>,
        stop: &'a dyn Fn() -> bool,
    ) -> Self {
        ihdr[..4].copy_from_slice(&size[0].to_be_bytes());
        ihdr[4..8].copy_from_slice(&size[1].to_be_bytes());
        let mut header = crate::anim_container_sniff::PNG.to_vec();
        header.extend_from_slice(&13u32.to_be_bytes());
        header.extend_from_slice(b"IHDR");
        header.extend_from_slice(&ihdr);
        header.extend_from_slice(&crc32_parts(&[b"IHDR", &ihdr]).to_be_bytes());
        let mut pieces = vec![Piece::Header(Cow::Owned(header))];
        pieces.extend(shared.map(Piece::Payload));
        for (range, crc) in data {
            let mut prefix = ((range.end - range.start) as u32).to_be_bytes().to_vec();
            prefix.extend_from_slice(b"IDAT");
            pieces.push(Piece::Header(Cow::Owned(prefix)));
            pieces.push(Piece::Payload(range));
            pieces.push(Piece::Header(Cow::Owned(crc.to_be_bytes().to_vec())));
        }
        pieces.push(Piece::Header(Cow::Borrowed(b"\0\0\0\0IEND\xaeB`\x82")));
        Self::new(input, pieces, stop)
    }
}

impl BufRead for Stream<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        let i = self.ends.partition_point(|&end| end <= self.position);
        if i == self.pieces.len() {
            return Ok(&[]);
        }
        let start = if i == 0 { 0 } else { self.ends[i - 1] };
        let offset = self.position - start;
        match &self.pieces[i] {
            Piece::Header(bytes) => Ok(&bytes[offset as usize..]),
            Piece::Payload(range) => {
                let at = range.start + offset;
                match self.input {
                    Encoded::Memory(bytes) => Ok(&bytes[at as usize..range.end as usize]),
                    #[cfg(windows)]
                    Encoded::Disk(_) => {
                        if !self.cached.contains(&at) {
                            if (self.stop)() {
                                // Read adapters can retry Interrupted indefinitely.
                                return Err(io::Error::other("Animation stream cancelled"));
                            }
                            let n = (range.end - at).min(self.buffer.len() as u64) as usize;
                            self.input.read_exact_at(at, &mut self.buffer[..n])?;
                            self.cached = at..at + n as u64;
                        }
                        let end = self.cached.end.min(range.end);
                        Ok(&self.buffer
                            [(at - self.cached.start) as usize..(end - self.cached.start) as usize])
                    }
                }
            }
        }
    }

    fn consume(&mut self, n: usize) {
        self.position += n as u64;
    }
}

impl Read for Stream<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let bytes = self.fill_buf()?;
        let n = out.len().min(bytes.len());
        out[..n].copy_from_slice(&bytes[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl Seek for Stream<'_> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let position = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.ends.last().copied().unwrap_or(0).checked_add_signed(n),
        }
        .ok_or_else(|| invalid("Invalid animation stream seek"))?;
        self.position = position;
        Ok(position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anim_borrowed_stream_seeks_across_headers_empty_chunks_and_payloads() {
        let source = Encoded::Memory(vec![b'c', b'd', b'e'].into());
        let mut stream = Stream::new(
            &source,
            vec![
                Piece::Header(Cow::Borrowed(b"ab")),
                Piece::Payload(0..0),
                Piece::Payload(0..3),
            ],
            &|| false,
        );
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"abcde");
        stream.seek(SeekFrom::Start(1)).unwrap();
        let mut three = [0; 3];
        stream.read_exact(&mut three).unwrap();
        assert_eq!(&three, b"bcd");
        stream.seek(SeekFrom::End(-2)).unwrap();
        assert_eq!(stream.fill_buf().unwrap(), b"de");
        assert!(stream.seek(SeekFrom::Current(-10)).is_err());
        stream.seek(SeekFrom::Start(100)).unwrap();
        assert!(stream.fill_buf().unwrap().is_empty());
    }
}
