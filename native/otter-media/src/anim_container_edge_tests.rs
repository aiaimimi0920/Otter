//! Hand-built chunk boundaries exercise fallback IDAT, Adam7 and nontransparent ANIM disposal.
use super::*;
use crate::{anim_composite::scanlines, record_apng_chunks::crc32_parts};

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(bytes);
    out.extend_from_slice(&crc32_parts(&[kind, bytes]).to_be_bytes());
}

fn stored_zlib(bytes: &[u8]) -> Vec<u8> {
    let len = bytes.len() as u16;
    let mut out = vec![0x78, 0x01, 0x01];
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&(!len).to_le_bytes());
    out.extend_from_slice(bytes);
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&(b << 16 | a).to_be_bytes());
    out
}

fn adam7(size: [u32; 2], rgba: [u8; 4]) -> Vec<u8> {
    let mut raw = Vec::new();
    for (_, x, dx) in scanlines(size, true) {
        raw.push(0); // Filter::NoFilter for this pass row.
        for _ in (x..size[0] as usize).step_by(dx) {
            raw.extend_from_slice(&rgba);
        }
    }
    stored_zlib(&raw)
}

fn fallback_apng() -> Vec<u8> {
    let mut out = crate::anim_container_sniff::PNG.to_vec();
    let mut header = [0; 13];
    header[..4].copy_from_slice(&2u32.to_be_bytes());
    header[4..8].copy_from_slice(&2u32.to_be_bytes());
    header[8] = 8;
    header[9] = 6;
    header[12] = 1;
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"acTL", &[0, 0, 0, 52, 0, 0, 0, 0]);
    chunk(&mut out, b"IDAT", &adam7([2, 2], [0, 0, 255, 255]));
    let mut sequence = 0u32;
    for i in 0..52 {
        let size: [u32; 2] = if i == 0 { [2, 2] } else { [1, 1] };
        let mut control = [0; 26];
        control[..4].copy_from_slice(&sequence.to_be_bytes());
        sequence += 1;
        control[4..8].copy_from_slice(&size[0].to_be_bytes());
        control[8..12].copy_from_slice(&size[1].to_be_bytes());
        control[21] = 1;
        control[23] = 20;
        control[24] = if i % 3 == 1 {
            2
        } else if i % 3 == 2 {
            1
        } else {
            0
        };
        control[25] = u8::from(i != 0);
        chunk(&mut out, b"fcTL", &control);
        let compressed = adam7(
            size,
            if i == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 128]
            },
        );
        for part in compressed.chunks(3) {
            let mut data = sequence.to_be_bytes().to_vec();
            sequence += 1;
            data.extend_from_slice(part);
            chunk(&mut out, b"fdAT", &data);
        }
    }
    chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn anim_apng_fallback_split_fdat_adam7_and_previous_checkpoint_pixels() {
    let bytes = fallback_apng();
    let direct = Sequence::decode(bytes.clone().into_boxed_slice().into_vec().into(), &|| {
        false
    })
    .unwrap()
    .unwrap();
    assert_eq!(
        &*direct.first().pixels,
        &RED.repeat(4),
        "fallback blue must not become frame zero"
    );
    let frame = direct.frame(1).unwrap();
    assert_eq!(&frame.pixels[..4], &[0, 128, 127, 255]);
    assert_eq!(&frame.pixels[4..], &RED.repeat(3));
    super::checkpoints::compare(bytes.clone());
    let mut corrupt = bytes;
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(Sequence::decode(corrupt.into_boxed_slice().into_vec().into(), &|| false).is_err());
}

#[test]
fn anim_webp_background_is_premultiplied_and_restored_after_disposal() {
    let mut bytes = webp(52);
    assert_eq!(&bytes[30..34], b"ANIM");
    bytes[38..42].copy_from_slice(&[10, 20, 30, 128]);
    let sequence = Sequence::decode(bytes.clone().into_boxed_slice().into_vec().into(), &|| {
        false
    })
    .unwrap()
    .unwrap();
    assert_eq!(
        &sequence.frame(2).unwrap().pixels[8..],
        &[5, 10, 15, 128].repeat(2)
    );
    super::checkpoints::compare(bytes);
}

#[test]
fn anim_stream_static_probe_skips_payload_without_reading_or_allocating_it() {
    use std::io::{Cursor, Read, Seek, SeekFrom};
    struct Probe {
        source: Cursor<Vec<u8>>,
        read: usize,
    }
    impl Read for Probe {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let n = self.source.read(out)?;
            self.read += n;
            Ok(n)
        }
    }
    impl Seek for Probe {
        fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
            self.source.seek(from)
        }
    }
    let mut bytes = crate::anim_container_sniff::PNG.to_vec();
    chunk(&mut bytes, b"IHDR", &[0; 13]);
    bytes.extend_from_slice(&(128u32 << 20).to_be_bytes());
    bytes.extend_from_slice(b"IDAT");
    let mut source = Probe {
        source: Cursor::new(bytes),
        read: 0,
    };
    assert!(crate::anim_stream_probe::format(&mut source, &|| false)
        .unwrap()
        .is_none());
    assert!(
        source.read < 64,
        "static pixels are left entirely to the existing decoder"
    );
}
